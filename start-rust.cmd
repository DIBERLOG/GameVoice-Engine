@echo off
cd /d "%~dp0"
if exist rust-app\target\release\gamevoice-engine.exe (
  start "" rust-app\target\release\gamevoice-engine.exe
  exit /b
)
cargo run --release --manifest-path rust-app\Cargo.toml
if errorlevel 1 pause
