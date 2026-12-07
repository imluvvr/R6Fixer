//! Well-known Windows locations, gathered in one struct so tests can point everything at a
//! temporary directory.

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Locations {
    pub documents: PathBuf,
    pub local_app_data: PathBuf,
    pub program_data: PathBuf,
    pub program_files: PathBuf,
    pub program_files_x86: PathBuf,
}

fn env_path(name: &str, fallback: &str) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(fallback))
}

impl Locations {
    pub fn from_env() -> Self {
        let home = dirs::home_dir().unwrap_or_default();
        Self {
            // Asks Windows for the real Documents folder, which OneDrive may have moved.
            documents: dirs::document_dir().unwrap_or_else(|| home.join("Documents")),
            local_app_data: dirs::data_local_dir().unwrap_or_else(|| home.join("AppData\\Local")),
            program_data: env_path("ProgramData", r"C:\ProgramData"),
            program_files: env_path("ProgramFiles", r"C:\Program Files"),
            program_files_x86: env_path("ProgramFiles(x86)", r"C:\Program Files (x86)"),
        }
    }

    /// `Documents\My Games\Rainbow Six - Siege`: one sub-folder per profile ID.
    pub fn r6_documents(&self) -> PathBuf {
        self.documents.join("My Games").join("Rainbow Six - Siege")
    }

    pub fn ubisoft_launcher_local(&self) -> PathBuf {
        self.local_app_data.join("Ubisoft Game Launcher")
    }

    pub fn ubisoft_launcher_program_data(&self) -> PathBuf {
        self.program_data.join("Ubisoft").join("Ubisoft Game Launcher")
    }
}
