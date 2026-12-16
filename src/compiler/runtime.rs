/// Scratch-compatible runtime profiles that affect which extension blocks a project can use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Runtime {
    #[default]
    Scratch,
    TurboWarp,
}

impl Runtime {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Scratch => "scratch",
            Self::TurboWarp => "turbowarp",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "scratch" => Some(Self::Scratch),
            "turbowarp" => Some(Self::TurboWarp),
            _ => None,
        }
    }

    fn supports_extension(self, extension: &str) -> bool {
        if !EXTENSION_IDS.contains(&extension) {
            // TurboWarp custom extensions need URL metadata and are intentionally not implied here.
            return false;
        }
        match self {
            // The extensions that ship with Scratch are part of both runtimes' block set.
            Self::Scratch => !TURBOWARP_ONLY_EXTENSIONS.contains(&extension),
            Self::TurboWarp => true,
        }
    }
}
