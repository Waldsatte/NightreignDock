# 打包 Nightreign Dock 安装程序：先编 NRD 正式版，再把它嵌进安装程序，产物放到 dist\。
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }

Push-Location (Join-Path $root 'src-tauri'); cargo build --release; $ok = $?; Pop-Location
if (-not $ok) { throw 'NRD 正式版编译失败' }
Push-Location $PSScriptRoot; cargo build --release; $ok = $?; Pop-Location
if (-not $ok) { throw '安装程序编译失败' }

$ver = (Select-String -Path (Join-Path $root 'src-tauri\Cargo.toml') -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
$out = Join-Path $dist "NightreignDock-Setup-$ver.exe"
Copy-Item (Join-Path $target 'release\nightreign-dock-setup.exe') $out -Force
"已生成：$out"
