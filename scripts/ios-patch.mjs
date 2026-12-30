#!/usr/bin/env node
/**
 * Post-`tauri ios init` patch script (runs on the macOS CI runner).
 *
 * 1. Configures AVAudioSession to the `playback` category in the generated
 *    main.mm, so music keeps playing when the iPhone is locked or the app is
 *    in the background (combined with UIBackgroundModes=audio from
 *    src-tauri/Info.ios.plist).
 * 2. Adds `AVFoundation.framework` to the generated project.yml (needed to
 *    link AVAudioSession) and regenerates the Xcode project with xcodegen.
 * 3. Regenerates the iOS AppIcon PNGs from src-tauri/icons/icon.png using the
 *    built-in macOS `sips` tool (otherwise the Tauri template logo is used).
 *
 * The script is idempotent and only touches the generated project under
 * src-tauri/gen/apple, which is not committed (it is recreated on every CI run).
 */
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const projectRoot = path.resolve(__dirname, "..");
const genAppleDir = path.join(projectRoot, "src-tauri", "gen", "apple");

const MARKER = "[Auralys] AVAudioSessionCategoryPlayback";
const AV_IMPORT = "#import <AVFoundation/AVFoundation.h>";

function walk(dir, filter, results = []) {
  if (!fs.existsSync(dir)) return results;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      walk(full, filter, results);
    } else if (filter(full, entry.name)) {
      results.push(full);
    }
  }
  return results;
}

function patchAudioSession() {
  const mainFiles = walk(genAppleDir, (_full, name) => name === "main.mm");
  if (mainFiles.length === 0) {
    throw new Error(
      `No main.mm found under ${genAppleDir}. Run \`npx tauri ios init\` first.`
    );
  }

  for (const file of mainFiles) {
    let source = fs.readFileSync(file, "utf8");
    if (source.includes(MARKER)) {
      console.log(`[ios-patch] Audio session already patched: ${path.relative(projectRoot, file)}`);
      continue;
    }

    if (!source.includes(AV_IMPORT)) {
      source = source.replace(
        /(#include\s+"bindings\/bindings\.h"[ \t]*\n)/,
        `$1\n${AV_IMPORT}\n`
      );
    }

    const audioSessionBlock = [
      `\t// ${MARKER}: play even when the Ring/Silent switch is on silent and keep`,
      "\t// audio alive in the background / on the lock screen.",
      "\t@autoreleasepool {",
      "\t\tNSError *audioSessionError = nil;",
      "\t\t[[AVAudioSession sharedInstance] setCategory:AVAudioSessionCategoryPlayback error:&audioSessionError];",
      "\t\tif (audioSessionError != nil) {",
      '\t\t\tNSLog(@"[Auralys] AVAudioSession setCategory failed: %@", audioSessionError);',
      "\t\t}",
      "\t}",
      "",
      "\tffi::start_app();",
    ].join("\n");

    if (!source.includes("ffi::start_app();")) {
      throw new Error(`Unexpected main.mm layout (no ffi::start_app() call): ${file}`);
    }
    source = source.replace("\tffi::start_app();", audioSessionBlock);
    fs.writeFileSync(file, source);
    console.log(`[ios-patch] Patched AVAudioSession playback category: ${path.relative(projectRoot, file)}`);
  }
}

function patchXcodeProjectFrameworks() {
  const projectYml = path.join(genAppleDir, "project.yml");
  if (!fs.existsSync(projectYml)) {
    throw new Error(
      `Expected the generated XcodeGen spec at ${projectYml}. Run \`npx tauri ios init\` first.`
    );
  }

  let yml = fs.readFileSync(projectYml, "utf8");
  const alreadyLinked = /^\s*-\s*sdk:\s*AVFoundation\.framework\s*$/m.test(yml);

  if (!alreadyLinked) {
    // Add AVFoundation next to the other linked system frameworks listed under
    // target.<app>_iOS.dependencies (Tauri's template always links WebKit.framework).
    const anchor = /^([ \t]*)-\s*sdk:\s*(?:WebKit|UIKit)\.framework[ \t]*$/m;
    const match = anchor.exec(yml);
    if (!match) {
      throw new Error(
        `Could not find the WebKit/UIKit framework entry in ${projectYml}; ` +
          "the Tauri iOS template layout probably changed. Update scripts/ios-patch.mjs."
      );
    }
    const indent = match[1];
    yml = yml.replace(
      anchor,
      (line) => `${line}\n${indent}- sdk: AVFoundation.framework`
    );
    fs.writeFileSync(projectYml, yml);
    console.log("[ios-patch] Added AVFoundation.framework to project.yml");
  } else {
    console.log("[ios-patch] AVFoundation.framework already present in project.yml");
  }

  // The build step runs xcodebuild on the existing .xcodeproj, so regenerate it
  // from the patched spec. xcodegen only exists on the macOS runner.
  if (process.platform !== "darwin") {
    console.log("[ios-patch] Skipping xcodegen regeneration (not macOS).");
    return;
  }
  execFileSync("xcodegen", ["generate", "--spec", "project.yml"], {
    cwd: genAppleDir,
    stdio: "inherit",
  });
  console.log("[ios-patch] Regenerated Xcode project with AVFoundation linked");
}

function parseIconPixelSize(fileName) {
  // AppIcon-20x20@2x.png | AppIcon-20x20@2x-1.png | AppIcon-83.5x83.5@2x.png | AppIcon-512@2x.png
  const match = /^AppIcon-(\d+(?:\.\d+)?)(?:x(\d+(?:\.\d+)?))?@(\d+(?:\.\d+)?)x(?:-\d+)?\.png$/.exec(fileName);
  if (!match) return null;
  const pointSize = parseFloat(match[1]);
  const scale = parseFloat(match[3]);
  return Math.round(pointSize * scale);
}

function regenerateAppIcons() {
  if (process.platform !== "darwin") {
    console.log("[ios-patch] Skipping AppIcon regeneration (sips is only available on macOS).");
    return;
  }

  const sourceIcon = path.join(projectRoot, "src-tauri", "icons", "icon.png");
  if (!fs.existsSync(sourceIcon)) {
    console.log("[ios-patch] src-tauri/icons/icon.png not found, keeping template icons.");
    return;
  }

  const iconSets = walk(genAppleDir, (_full, name) => name === "Contents.json").filter((file) =>
    file.endsWith(`AppIcon.appiconset${path.sep}Contents.json`)
  );
  if (iconSets.length === 0) {
    console.log("[ios-patch] No AppIcon.appiconset found, skipping icon regeneration.");
    return;
  }

  let regenerated = 0;
  for (const contentsJson of iconSets) {
    const iconDir = path.dirname(contentsJson);
    for (const entry of fs.readdirSync(iconDir)) {
      const px = parseIconPixelSize(entry);
      if (!px) continue;
      const outPath = path.join(iconDir, entry);
      try {
        execFileSync("sips", ["-z", String(px), String(px), sourceIcon, "--out", outPath], {
          stdio: "ignore",
        });
        regenerated++;
      } catch (error) {
        console.warn(`[ios-patch] sips failed for ${entry}: ${error.message}`);
      }
    }
  }
  console.log(`[ios-patch] Regenerated ${regenerated} iOS AppIcon PNG(s) from src-tauri/icons/icon.png (source is 512px, upscaled as needed).`);
}

patchAudioSession();
patchXcodeProjectFrameworks();
regenerateAppIcons();
console.log("[ios-patch] Done.");
