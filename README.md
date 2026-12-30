# Antigravity Account Switcher (`agy-switch`)

Aplikasi Windows native berbasis **Rust** untuk berpindah akun **Google Antigravity Desktop & CLI (`agy`)** dengan cepat (mode *Swap & Relaunch*) tanpa harus sign-out dan login ulang lewat browser setiap saat.

## Fitur Utama

- **Sinkron Desktop + CLI:** Menukar sesi terpadu Antigravity (*Windows Credential Manager* `gemini:antigravity-unified`, `%USERPROFILE%\.gemini\antigravity-unified-session\`, dan `%APPDATA%\Antigravity\credential-user-scope`) sehingga akun **Antigravity Desktop** dan **Antigravity CLI** langsung ikut berganti sekaligus.
- **Swap & Relaunch Otomatis:** Menutup proses `Antigravity.exe` secara halus, menukar sesi aktif, lalu membuka ulang Antigravity Desktop otomatis.
- **Aman dengan Windows DPAPI:** Semua snapshot sesi dienkripsi menggunakan Windows DPAPI (`CryptProtectData`) di `%LOCALAPPDATA%\agy-switch\vault\` — hanya dapat didekripsi oleh user Windows yang sama di mesin ini.
- **Riwayat & Workspace Tetap Aman:** Tidak menyentuh folder `conversations/`, `brain/`, `mcp/`, maupun `Preferences`.
- **Anti-Hilang Token:** Sebelum berpindah akun, sesi yang sedang aktif otomatis di-refresh ke profil asalnya (atau di-backup ke `vault/_last_unsaved.bin` jika belum disimpan).
- **2 Mode Penggunaan:**
  - `agy-switch-gui.exe` — Aplikasi Desktop + **System Tray** (klik 1x langsung switch akun, minimize ke tray saat ditutup).
  - `agy-switch.exe` — CLI cepat untuk PowerShell / CMD.

## Build dari Source

```powershell
cargo test
cargo build --release
```

Binary hasil build tersedia di:
- `target\release\agy-switch-gui.exe` (GUI + System Tray)
- `target\release\agy-switch.exe` (CLI)

## Cara Pakai Cepat

### 1. GUI + System Tray
Jalankan `target\release\agy-switch-gui.exe`:
1. Pastikan kamu sudah login ke akun pertama di Antigravity Desktop.
2. Klik **+ Simpan Akun Aktif** dan beri nama (mis. `Personal`).
3. Klik **Login Akun Baru** — Antigravity akan logout dan terbuka ulang untuk login akun kedua (mis. `Kerja`).
4. Setelah selesai login akun kedua, klik **+ Simpan Akun Aktif** dan beri nama `Kerja`.
5. Sekarang kamu bisa klik **Switch** di jendela utama atau klik kanan ikon di **System Tray** untuk ganti akun instan!

### 2. CLI (`agy-switch.exe`)

```powershell
# Lihat status akun aktif
.\target\release\agy-switch.exe status

# Simpan akun yang sedang login sekarang
.\target\release\agy-switch.exe save personal --email kamu@gmail.com --notes Pro

# Logout sesi aktif & buka Antigravity untuk login akun lain
.\target\release\agy-switch.exe new-login

# Lihat daftar profil tersimpan
.\target\release\agy-switch.exe list

# Pindah akun (tutup Desktop -> tukar sesi -> buka ulang Desktop)
.\target\release\agy-switch.exe use kerja

# Pindah akun tanpa membuka ulang Desktop (khusus CLI)
.\target\release\agy-switch.exe use kerja --no-relaunch

# Ganti nama / hapus profil
.\target\release\agy-switch.exe rename kerja kantor
.\target\release\agy-switch.exe remove kantor

# Buka jendela GUI dari CLI
.\target\release\agy-switch.exe gui
```
