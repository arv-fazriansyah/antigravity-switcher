# Antigravity Account Switcher — Design Document

**Date:** 2026-12-30  
**Target Platform:** Windows (10/11)  
**Language:** Rust  
**Project Path:** `C:\Users\Fazriansyah\Project-AI\antigravity-switcher`

---

## 1. Intent & Why

Google Antigravity Desktop and Antigravity CLI (`agy`) maintain a single active Google account session per machine via a shared unified session (`gemini:antigravity-unified` in Windows Credential Manager plus session metadata files). Switching between personal, work, or multiple Google accounts normally requires signing out, going through browser OAuth, and signing back in every time.

This application provides a fast, safe, one-click (GUI/Tray) and one-command (CLI) way to save multiple Antigravity account sessions and swap between them in seconds—synchronizing both **Antigravity Desktop** and **Antigravity CLI** at once while preserving local conversations, workspaces, and settings.

---

## 2. Goals, Non-Goals & Anti-Goals

### Goals
- **One-click / one-command switch (Swap & Relaunch):** Close Antigravity Desktop gracefully, atomically swap the active unified session, and relaunch Antigravity Desktop already signed into the target account.
- **Desktop + CLI sync:** Swapping the unified session switches both Antigravity Desktop and `agy` CLI simultaneously.
- **Secure local storage:** Never store OAuth tokens or credential blobs in plaintext on disk. Encrypt every saved session snapshot using Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`), scoped to the current Windows user.
- **Preserve local work:** Never modify or delete `conversations/`, `brain/`, `mcp/`, `Preferences`, or workspace files.
- **Safe against token loss:** Before switching away from a live session, auto-refresh the matching saved profile's snapshot (or back up an unsaved session to a recovery slot) so refreshed tokens are never lost.
- **Zero-friction Windows UX:** No console window flashing when opening the GUI/Tray app, and proper synchronous stdout/exit codes when using the CLI from PowerShell/CMD.

### Non-Goals
- Running multiple Antigravity Desktop instances concurrently with different accounts (isolated multi-profile mode).
- Directly calling Google OAuth APIs or scraping quota/billing endpoints.
- Cross-platform macOS/Linux support in v1 (Windows-native APIs are used directly for reliability).

### Anti-Goals
- Writing plaintext credentials/tokens to JSON, logs, or terminal output.
- Force-killing active `agy` CLI terminal sessions without user intent.
- Corrupting `%APPDATA%\Antigravity` or `%USERPROFILE%\.gemini` if a switch is interrupted mid-way.

---

## 3. Approaches Considered

1. **Native Rust GUI (`eframe/egui`) + System Tray (`tray-icon`) + CLI (`clap`) — *Selected***
   - Pure Rust, no Node/WebView2 runtime overhead, fast native UI, system tray quick-switch menu, and full CLI support.
   - *Trade-off:* Slightly longer initial compile and ~6–10 MB binaries compared to TUI-only, in exchange for effortless desktop/tray + terminal workflows.
2. **CLI + Terminal UI (`clap` + `ratatui`)**
   - Tiny binary and instant startup, but lacks a Windows desktop window and system tray menu.
3. **Tauri Desktop App (Rust + Web frontend)**
   - Flexible web styling, but heavier toolchain (Node + WebView2) than needed for a lightweight utility.

### Windows Binary Architecture Decision (Builder Call)
On Windows, a single binary cannot simultaneously hide the console window on double-click (`windows` subsystem) and block synchronously with stdout in PowerShell (`console` subsystem). Therefore, the Cargo package builds **one shared core library (`src/lib.rs`)** and **two lightweight binaries**:
- `agy-switch-gui.exe` (`#![windows_subsystem = "windows"]`) — Desktop GUI + System Tray (zero console flash).
- `agy-switch.exe` (console subsystem) — Full CLI (`list`, `status`, `save`, `use`, `new-login`, `rename`, `remove`, plus `gui` to launch `agy-switch-gui.exe`).

---

## 4. Technical Design

### 4.1 Antigravity Session Surface (What Gets Swapped)
A `SessionSnapshot` captures and restores three items:
1. **Windows Credential Manager entry:** `gemini:antigravity-unified` (`CRED_TYPE_GENERIC`), read/written/deleted via Win32 `CredReadW`, `CredWriteW`, `CredDeleteW` (preserving `UserName`, `CredentialBlob`, and `Persist`).
2. **Unified session file:** `%USERPROFILE%\.gemini\antigravity-unified-session\antigravity-unified-session` (optional raw bytes).
3. **Desktop credential scope file:** `%APPDATA%\Antigravity\credential-user-scope` (optional raw bytes).

### 4.2 Vault & Metadata Storage
Stored under `%LOCALAPPDATA%\agy-switch\` (overridable via `AGY_SWITCH_HOME` for isolated testing):
- `profiles.json` — Non-secret metadata:
  - `active_profile_id: Option<String>`
  - `settings`: `auto_relaunch_desktop` (default `true`), `desktop_exe_path` (default auto-detected `%LOCALAPPDATA%\Programs\antigravity\Antigravity.exe`)
  - `profiles`: list of `{ id, name, email, notes, created_at, updated_at, last_used_at, fingerprint }`
    - `fingerprint`: SHA-256 hex digest of the credential blob, allowing live detection of which saved profile is currently active even if switched outside the app.
- `vault/<id>.bin` — DPAPI-encrypted serialized `SessionSnapshot`.
- `vault/_last_unsaved.bin` — Automatic safety backup if the user switches away from a live session that hasn't been saved yet.

All file writes use atomic write-to-temp + rename.

### 4.3 Swap & Relaunch Flow
When switching to profile `P`:
1. Verify `P` exists and its DPAPI vault snapshot decrypts cleanly before touching live state.
2. Read the current live session:
   - If its fingerprint matches a saved profile `C`, silently update `C`'s vault snapshot so fresh OAuth tokens are preserved.
   - If it is non-empty and matches no saved profile, save it to `vault/_last_unsaved.bin`.
3. Detect running `Antigravity.exe` processes:
   - Send `WM_CLOSE` to its top-level windows and wait up to 5 seconds for graceful exit.
   - If still running, terminate cleanly and wait for exit so file locks release.
4. Apply `P`'s snapshot:
   - Write `gemini:antigravity-unified` to Windows Credential Manager.
   - Atomically write (or remove if absent in snapshot) `antigravity-unified-session` and `credential-user-scope`.
5. Update `profiles.json` (`active_profile_id`, `last_used_at`).
6. If `auto_relaunch_desktop` is enabled (and `--no-relaunch` was not passed), spawn `Antigravity.exe` detached.

### 4.4 Adding a New Account Flow
- **Save Current (`save`):** Captures the currently logged-in Antigravity session under a user-chosen name (plus optional email/notes label).
- **New Login (`new-login`):** Backs up current session (same safety rule as step 2 above), closes Antigravity Desktop, clears the active unified session (`CredDeleteW` + removes the two session files), and relaunches Antigravity Desktop so the user can sign into a new Google account. Afterward, the user clicks/runs **Save Current** to store it.

### 4.5 GUI & System Tray (`agy-switch-gui.exe`)
- Compact native window (~440×580 px) with clean dark theme:
  - **Active Status Banner:** Shows currently active profile name (or "Sesi aktif belum disimpan"), email/notes, and whether Antigravity Desktop is running.
  - **Profile Cards:** Each card shows name, optional email/notes badge, last used time, active indicator, 1-click **Switch** button, **Edit** (rename/email/notes), and **Hapus** (with confirmation).
  - **Action Bar:** `+ Simpan Akun Aktif`, `Login Akun Baru`, `Buka Antigravity`, and `Auto-relaunch` checkbox.
  - **Toast/Status Bar:** Clear feedback during close -> swap -> relaunch and actionable error messages.
- **System Tray Icon:**
  - Menu lists all saved profiles (with checkmark on active) for instant 1-click switch without opening the window.
  - `Buka Jendela`, `Login Akun Baru`, `Keluar`.
  - Clicking the window close (`X`) button minimizes to tray (with an option to quit from tray).

### 4.6 CLI Commands (`agy-switch.exe`)
- `agy-switch list [--json]`
- `agy-switch status [--json]`
- `agy-switch save <name> [--email <email>] [--notes <notes>] [--overwrite]`
- `agy-switch use <name> [--no-relaunch]`
- `agy-switch new-login [--no-relaunch]`
- `agy-switch rename <old_name> <new_name>`
- `agy-switch remove <name> [--yes]`
- `agy-switch gui` (launches `agy-switch-gui.exe` detached)

---

## 5. Testing & Verification Strategy

- **Unit tests (isolated, no real OS credential mutation):**
  - Mock/trait abstraction for `CredentialStore`, `SessionFiles`, `CryptoProvider`, and `ProcessManager`.
  - Test save, switch, auto-refresh of outgoing profile, unsaved-session backup, new-login clear, rename, remove, duplicate name validation, and corrupt-vault guard (live state untouched on decrypt failure).
- **Windows DPAPI integration test:** Round-trip `dpapi_encrypt` -> `dpapi_decrypt` on Windows.
- **Build & CLI smoke test:** `cargo test`, `cargo build --release`, and `--help` / isolated `AGY_SWITCH_HOME` smoke runs.
