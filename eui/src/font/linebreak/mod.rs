//! Unicode 10 compatibility wrapper. Data and algorithm: xi-unicode via Fontdue 0.8.0,
//! Copyright 2016 The xi-editor Authors, Apache-2.0; see LICENSE-APACHE and NOTICE.
mod tables;
use tables::*;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Opportunity {
    None,
    Soft,
    Hard,
}
pub(super) struct Linebreaker {
    state: u8,
}
impl Linebreaker {
    pub fn new() -> Self {
        Self { state: 0 }
    }
    /// Break opportunity immediately before this scalar. Input uses Rust's safe char iterator.
    pub fn next(&mut self, scalar: char) -> Opportunity {
        let cp = scalar as usize;
        let class = if cp < 0x800 {
            LINEBREAK_1_2[cp]
        } else if cp < 0x10000 {
            let child = LINEBREAK_3_ROOT[cp >> 6];
            LINEBREAK_3_CHILD[child as usize * 64 + (cp & 63)]
        } else {
            let mid = LINEBREAK_4_ROOT[cp >> 12];
            let leaf = LINEBREAK_4_MID[mid as usize * 64 + ((cp >> 6) & 63)];
            LINEBREAK_4_LEAVES[leaf as usize * 64 + (cp & 63)]
        };
        let value =
            LINEBREAK_STATE_MACHINE[self.state as usize * N_LINEBREAK_CATEGORIES + class as usize];
        if (value as i8) < 0 {
            self.state = value & 63;
            if value >= 0xc0 {
                Opportunity::Hard
            } else {
                Opportunity::Soft
            }
        } else {
            self.state = value;
            Opportunity::None
        }
    }
}
