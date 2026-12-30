# Antigravity Account Switcher (`v1.0.0`)

Aplikasi Windows native berbasis **Rust** untuk berpindah akun **Google Antigravity Desktop & CLI (`agy`)** dengan cepat (mode *Swap & Relaunch*) tanpa harus sign-out dan login ulang lewat browser setiap saat.

## Fitur Utama

- **Sinkron Desktop + CLI:** Menukar sesi terpadu Antigravity (*Windows Credential Manager* `gemini:antigravity-unified`, `%USERPROFILE%\.gemini\antigravity-unified-session\`, dan `%APPDATA%\Antigravity\credential-user-scope`) sehingga akun **Antigravity Desktop** dan **Antigravity CLI** langsung ikut berganti sekaligus.
- **Swap & Relaunch Otomatis:** Menutup proses `Antigravity.exe` secara halus, menukar sesi aktif, lalu membuka ulang Antigravity Desktop otomatis.
- **Aman dengan Windows DPAPI:** Semua snapshot sesi dienkripsi menggunakan Windows DPAPI (`CryptProtectData`) di `%LOCALAPPDATA%\agy-switch\vault\` — hanya dapat didekripsi oleh user Windows yang sama di mesin ini.
- **Riwayat & Workspace Tetap Aman:** Tidak menyentuh folder `conversations/`, `brain/`, `mcp/`, maupun `Preferences`.
- **Anti-Hilang Token:** Sebelum berpindah akun, sesi yang sedang aktif otomatis di-refresh ke profil asalnya (atau di-backup ke `vault/_last_unsaved.bin` jika belum disimpan).
- **GUI Ringkas + System Tray + Always on Top:** Jendela minimalis bergaya gelap, single-instance, minimize ke System Tray saat ditutup, dan switch akun 1 klik langsung dari menu klik-kanan tray.

## Build dari Source

```powershell
cargo test
cargo build --release
```

Binary hasil build tersedia di:
- `target\release\agy-switch-gui.exe`

## Cara Pakai Cepat

Jalankan `target\release\agy-switch-gui.exe`:
1. Pastikan kamu sudah login ke akun pertama di Antigravity Desktop.
2. Klik **+ Simpan Akun** dan beri nama (mis. `Personal`).
3. Klik **Login Baru** — Antigravity akan logout dan terbuka ulang untuk login akun kedua (mis. `Kerja`).
4. Setelah selesai login akun kedua, klik **+ Simpan Akun** dan beri nama `Kerja`.
5. Sekarang kamu bisa klik **Switch** di jendela utama atau klik kanan ikon di **System Tray** untuk ganti akun instan!
