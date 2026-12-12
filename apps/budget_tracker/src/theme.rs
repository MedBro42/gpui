use crate::ledger::Category;

pub const BACKGROUND: u32 = 0x0f1115;
pub const SURFACE: u32 = 0x171a21;
pub const SURFACE_SUNKEN: u32 = 0x0b0d11;
pub const SURFACE_HOVER: u32 = 0x1f232c;
pub const BORDER: u32 = 0x2a2f3a;
pub const TEXT: u32 = 0xe6e8ee;
pub const TEXT_MUTED: u32 = 0x8a90a0;
pub const ACCENT: u32 = 0x6c8cff;
pub const ACCENT_HOVER: u32 = 0x8aa3ff;
pub const SELECTION: u32 = 0x6c8cff55;
pub const POSITIVE: u32 = 0x3ccf8e;
pub const NEGATIVE: u32 = 0xf2667a;

pub fn category_color(category: Category) -> u32 {
    match category {
        Category::Food => 0xf5a524,
        Category::Housing => 0x6c8cff,
        Category::Transport => 0x22c3ee,
        Category::School => 0xb67cff,
        Category::Fun => 0xf472b6,
        Category::Other => 0x8a90a0,
    }
}
