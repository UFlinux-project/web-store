use crate::{category_label, rows, thousands};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Locale {
    #[default]
    En,
    Cs,
}

impl Locale {
    pub fn text<'a>(self, en: &'a str, cs: &'a str) -> &'a str {
        match self {
            Self::En => en,
            Self::Cs => cs,
        }
    }

    pub fn code(self) -> &'static str {
        self.text("en", "cs")
    }

    pub fn prefix(self) -> &'static str {
        self.text("", "cs/")
    }

    pub fn number(self, number: usize) -> String {
        let formatted = thousands(number);
        match self {
            Self::En => formatted,
            Self::Cs => formatted.replace(',', "\u{202f}"),
        }
    }

    pub fn category(self, id: &str) -> String {
        if self == Self::Cs {
            let label = match id {
                "AudioVideo" => "Zvuk a video",
                "Audio" => "Zvuk",
                "Video" => "Video",
                "Communication" => "Komunikace",
                "Development" => "Vývoj",
                "Education" => "Vzdělávání",
                "Game" | "Games" => "Hry",
                "Graphics" => "Grafika",
                "Network" | "Web" => "Internet",
                "Office" => "Kancelář",
                "Science" => "Věda",
                "Settings" | "System" => "Systém",
                "Utility" | "Utilities" => "Nástroje",
                "3DGraphics" => "3D grafika",
                "Accessibility" => "Přístupnost",
                "Amusement" => "Zábava",
                "ArcadeGame" => "Arkádové hry",
                "Building" => "Stavitelství",
                "Calculator" => "Kalkulačky",
                "Calendar" => "Kalendáře",
                "Chat" => "Chat",
                "Chemistry" => "Chemie",
                "Clock" => "Hodiny",
                "ComputerScience" => "Informatika",
                "ConsoleOnly" => "Terminál",
                "Construction" => "Konstrukce",
                "DataVisualization" => "Vizualizace dat",
                "DesktopSettings" => "Nastavení plochy",
                "Dictionary" => "Slovníky",
                "Documentation" => "Dokumentace",
                "Electronics" => "Elektronika",
                "Email" => "E-mail",
                "Emulator" => "Emulátory",
                "Feed" => "Čtečky kanálů",
                "FileTools" => "Práce se soubory",
                "FileTransfer" => "Přenos souborů",
                "Finance" => "Finance",
                "HamRadio" => "Radioamatérství",
                "IDE" => "Vývojová prostředí",
                "ImageProcessing" => "Zpracování obrazu",
                "InstantMessaging" => "Zasílání zpráv",
                "Languages" => "Jazyky",
                "Literature" => "Literatura",
                "Maps" => "Mapy",
                "Math" => "Matematika",
                "Mixer" => "Zvukové mixéry",
                "Music" => "Hudba",
                "News" => "Zprávy",
                "Photography" => "Fotografie",
                "Player" => "Přehrávače",
                "ProjectManagement" => "Řízení projektů",
                "Publishing" => "Publikování",
                "RasterGraphics" => "Rastrová grafika",
                "RemoteAccess" => "Vzdálený přístup",
                "Security" => "Zabezpečení",
                "Sequencer" => "Sekvencery",
                "Simulation" => "Simulace",
                "Sports" => "Sport",
                "TextEditor" => "Textové editory",
                "TextTools" => "Nástroje pro práci s textem",
                "Translation" => "Překlady",
                "Tuner" => "Ladičky",
                "VideoConference" => "Videokonference",
                "Viewer" => "Prohlížeče souborů",
                "WebBrowser" => "Webové prohlížeče",
                "WebDevelopment" => "Vývoj webu",
                "X-Karaoke" => "Karaoke",
                "COSMIC" | "GNOME" | "GTK" | "Java" | "KDE" | "Qt" => id,
                _ => return category_label(id),
            };
            return label.into();
        }
        category_label(id)
    }

    pub fn source(self, key: &str) -> String {
        match (self, key) {
            (Self::Cs, "apk:uflinux-apps") => "Aplikace UFlinux".into(),
            (Self::Cs, "apk:uflinux") => "Systém UFlinux".into(),
            _ => rows::source_word(key),
        }
    }

    pub fn shown(self, shown: usize, total: usize) -> String {
        let shown = self.number(shown);
        let total = self.number(total);
        match self {
            Self::En => format!("{shown} of {total}"),
            Self::Cs => format!("{shown} z {total}"),
        }
    }

    pub fn status(self, shown: usize, total: usize, query: &str) -> String {
        if !query.is_empty() && total == 0 {
            return match self {
                Self::En => format!("No apps match “{query}”."),
                Self::Cs => format!("Dotazu „{query}“ neodpovídají žádné aplikace."),
            };
        }
        let count = self.shown(shown, total);
        format!("{} {count}", self.text("Showing", "Zobrazeno"))
    }
}
