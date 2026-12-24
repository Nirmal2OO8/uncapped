#!/usr/bin/env bash
set -euo pipefail

npm run tauri -- android init --ci --skip-targets-install
sed -i 's/compileSdk = 37/compileSdk = 36/; s/targetSdk = 37/targetSdk = 36/' src-tauri/gen/android/app/build.gradle.kts
