//! Was Dienst und Oberfläche gemeinsam haben.
pub mod katalog;
pub mod leitung;
pub mod modell;
pub mod prozesse;
pub mod rechner;
pub mod sprache;

/// Name der Leitung, des Dienstes und des Programmordners.
pub const NAME: &str = "CommunityRGB";
pub const TITEL: &str = "Community RGB";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
