use std::process::Command;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use antigravity_switcher::SystemAccountManager;

#[derive(Parser)]
#[command(
    name = "agy-switch",
    version,
    about = "Switcher akun cepat untuk Antigravity Desktop & CLI (Windows)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Tampilkan semua profil akun yang tersimpan
    List {
        /// Output dalam format JSON
        #[arg(long)]
        json: bool,
    },
    /// Cek status akun aktif dan proses Antigravity Desktop
    Status {
        /// Output dalam format JSON
        #[arg(long)]
        json: bool,
    },
    /// Simpan sesi Antigravity yang sedang login sebagai profil baru
    Save {
        /// Nama profil (mis. personal, kerja)
        name: String,
        /// Label email opsional (untuk tampilan)
        #[arg(short, long)]
        email: Option<String>,
        /// Catatan/paket opsional (mis. Pro, Workspace, Free)
        #[arg(short, long)]
        notes: Option<String>,
        /// Timpa profil jika nama sudah ada
        #[arg(long)]
        overwrite: bool,
    },
    /// Berpindah ke profil akun lain (tutup Desktop -> tukar sesi -> buka ulang)
    Use {
        /// Nama atau ID profil tujuan
        name: String,
        /// Jangan buka ulang Antigravity Desktop setelah switch (cocok untuk CLI saja)
        #[arg(long)]
        no_relaunch: bool,
    },
    /// Logout sesi aktif dan buka ulang Antigravity untuk login akun Google baru
    NewLogin {
        /// Jangan buka ulang Antigravity Desktop otomatis
        #[arg(long)]
        no_relaunch: bool,
    },
    /// Ganti nama profil yang tersimpan
    Rename {
        /// Nama profil lama
        old_name: String,
        /// Nama profil baru
        new_name: String,
    },
    /// Hapus profil yang tersimpan dari vault
    Remove {
        /// Nama atau ID profil yang akan dihapus
        name: String,
    },
    /// Buka aplikasi GUI & System Tray (agy-switch-gui.exe)
    Gui,
}

fn main() {
    if let Err(err) = run() {
        eprintln!("Error: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();

    if matches!(cli.command, Commands::Gui) {
        return launch_gui();
    }

    let manager = SystemAccountManager::from_system_env()?;

    match cli.command {
        Commands::List { json } => {
            let (profiles, active_id) = manager.list_profiles()?;
            if json {
                let payload = serde_json::json!({
                    "active_profile_id": active_id,
                    "profiles": profiles,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
                return Ok(());
            }

            if profiles.is_empty() {
                println!("Belum ada profil tersimpan.");
                println!("Jalankan `agy-switch save <nama>` untuk menyimpan akun yang sedang login.");
                return Ok(());
            }

            println!("Profil Antigravity tersimpan ({}):", profiles.len());
            for p in &profiles {
                let marker = if active_id.as_deref() == Some(p.id.as_str()) {
                    "*"
                } else {
                    " "
                };
                let mut details = Vec::new();
                if let Some(email) = &p.email {
                    details.push(email.clone());
                }
                if let Some(notes) = &p.notes {
                    details.push(format!("[{notes}]"));
                }
                if details.is_empty() {
                    println!(" {marker} {}", p.name);
                } else {
                    println!(" {marker} {}  ({})", p.name, details.join(" "));
                }
            }
        }
        Commands::Status { json } => {
            let status = manager.status()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&status)?);
                return Ok(());
            }

            match &status.active_profile {
                Some(p) => {
                    let email = p
                        .email
                        .as_deref()
                        .map(|e| format!(" ({e})"))
                        .unwrap_or_default();
                    println!("Akun aktif     : {}{}", p.name, email);
                }
                None if status.live_session_unsaved => {
                    println!("Akun aktif     : Login aktif, belum disimpan ke profil");
                }
                None => {
                    println!("Akun aktif     : Tidak ada sesi login");
                }
            }
            println!(
                "Desktop App    : {}",
                if status.desktop_running {
                    "Sedang berjalan"
                } else {
                    "Tidak berjalan"
                }
            );
            println!(
                "Executable     : {}",
                status
                    .desktop_exe_path
                    .as_deref()
                    .unwrap_or("Tidak ditemukan")
            );
            println!("Total profil   : {}", status.total_profiles);
        }
        Commands::Save {
            name,
            email,
            notes,
            overwrite,
        } => {
            let saved = manager.save_current(&name, email, notes, overwrite)?;
            println!("Berhasil menyimpan sesi aktif ke profil '{}'.", saved.name);
        }
        Commands::Use { name, no_relaunch } => {
            let relaunch_override = if no_relaunch { Some(false) } else { None };
            let outcome = manager.switch_to(&name, relaunch_override)?;
            println!(
                "Berhasil berpindah ke profil '{}' (Desktop & CLI).",
                outcome.switched_to.name
            );
            if let Some(prev) = outcome.refreshed_previous_profile {
                println!("  - Sesi sebelumnya ('{prev}') otomatis diperbarui.");
            }
            if outcome.backed_up_unsaved_session {
                println!("  - Sesi aktif yang belum disimpan di-backup ke vault/_last_unsaved.bin.");
            }
            if outcome.closed_desktop_processes > 0 {
                println!(
                    "  - Menutup {} proses Antigravity Desktop.",
                    outcome.closed_desktop_processes
                );
            }
            if outcome.relaunched_desktop {
                println!("  - Antigravity Desktop dibuka kembali.");
            }
        }
        Commands::NewLogin { no_relaunch } => {
            let relaunch_override = if no_relaunch { Some(false) } else { Some(true) };
            let outcome = manager.new_login(relaunch_override)?;
            println!("Sesi aktif dibersihkan untuk login akun baru.");
            if let Some(prev) = outcome.refreshed_previous_profile {
                println!("  - Sesi sebelumnya ('{prev}') otomatis diperbarui.");
            }
            if outcome.backed_up_unsaved_session {
                println!("  - Sesi yang belum disimpan di-backup ke vault/_last_unsaved.bin.");
            }
            if outcome.relaunched_desktop {
                println!("  - Antigravity Desktop dibuka. Setelah login, jalankan `agy-switch save <nama>`.");
            }
        }
        Commands::Rename { old_name, new_name } => {
            let updated = manager.rename_profile(&old_name, &new_name)?;
            println!("Profil '{}' berhasil diubah menjadi '{}'.", old_name, updated.name);
        }
        Commands::Remove { name } => {
            let removed = manager.remove_profile(&name)?;
            println!("Profil '{}' telah dihapus.", removed.name);
        }
        Commands::Gui => unreachable!(),
    }

    Ok(())
}

fn launch_gui() -> Result<()> {
    let current_exe = std::env::current_exe().context("Gagal membaca lokasi executable")?;
    let gui_exe = current_exe.with_file_name("agy-switch-gui.exe");
    let target = if gui_exe.exists() {
        gui_exe
    } else {
        std::path::PathBuf::from("agy-switch-gui.exe")
    };

    Command::new(&target)
        .spawn()
        .with_context(|| format!("Gagal menjalankan GUI '{}'", target.display()))?;
    Ok(())
}
