# Antigravity Account Switcher Implementation Plan

**Goal:** Build a Windows-native Rust application (`agy-switch.exe` CLI + `agy-switch-gui.exe` GUI/System Tray) that securely saves and swaps Google Antigravity Desktop & CLI unified sessions via Swap & Relaunch.

**Architecture:** One shared Rust library (`src/lib.rs`) with trait-abstracted Windows OS boundaries (`CredentialStore`, `SessionFiles`, `CryptoProvider`, `ProcessManager`) backing `AccountManager`, consumed by a console CLI binary (`agy-switch`) and a zero-console-flash `eframe/egui` + `tray-icon` desktop binary (`agy-switch-gui`).

**Tech Stack:** Rust, `windows-sys` (Win32 CredMan, DPAPI, ToolHelp, User32), `clap`, `eframe`/`egui`, `tray-icon`, `serde`/`serde_json`, `sha2`, `chrono`, `uuid`.

**Spec:** `docs/superpowers/specs/2026-12-30-antigravity-switcher-design.md`

## Global Constraints
- Target OS: Windows 10/11 (`windows-sys` native APIs).
- Credential target: `gemini:antigravity-unified` (`CRED_TYPE_GENERIC`).
- Session files: `%USERPROFILE%\.gemini\antigravity-unified-session\antigravity-unified-session` and `%APPDATA%\Antigravity\credential-user-scope`.
- Vault encryption: Windows DPAPI (`CRYPTPROTECT_UI_FORBIDDEN`); never write plaintext credentials to disk or logs.
- Never touch `conversations/`, `brain/`, `mcp/`, or `Preferences`.
- All unit tests must run in isolated temp directories without mutating real Windows credentials.

## Tasks
1. **Scaffold Cargo project & data models** (`Cargo.toml`, `src/error.rs`, `src/models.rs`, `src/lib.rs`).
2. **Windows OS adapters** (`src/crypto.rs`, `src/credential.rs`, `src/session_files.rs`, `src/process.rs`, `src/storage.rs`) + DPAPI round-trip test.
3. **AccountManager core + unit tests** (`src/manager.rs`) covering save, overwrite, switch, outgoing auto-refresh, unsaved backup, corrupt vault guard, new-login, rename, update meta, remove.
4. **CLI binary** (`src/bin/agy-switch.rs`) with `list`, `status`, `save`, `use`, `new-login`, `rename`, `remove`, `gui`.
5. **GUI + System Tray binary** (`src/bin/agy-switch-gui.rs`) with dark-themed `eframe/egui` UI, live tray menu sync, 1-click switch, save/edit/delete dialogs, new-login flow, and minimize-to-tray.
6. **Verification** (`cargo test`, `cargo build --release`, CLI smoke tests with `AGY_SWITCH_HOME`).
