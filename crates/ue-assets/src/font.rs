//! `Font` objects: glyph rectangles on texture pages (spec: `docs/formats/font-format.md`).

use crate::payload;
use ue_package::{Error, Package, Reader, Result};

/// A glyph's rectangle on its page texture, in texels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub start_u: i32,
    pub start_v: i32,
    pub u_size: i32,
    pub v_size: i32,
}

#[derive(Debug, Clone)]
pub struct FontPage {
    /// Raw object reference (compact index) of the page texture.
    pub texture: i32,
    pub glyphs: Vec<Glyph>,
}

#[derive(Debug, Clone)]
pub struct Font {
    pub pages: Vec<FontPage>,
    /// Glyphs per page (a power of two; 256 / characters-per-page pages cover the 8-bit character set).
    pub characters_per_page: i32,
}

impl Font {
    pub fn load(pkg: &Package, export: usize) -> Result<Font> {
        let p = payload(pkg, export)?;
        let r = &mut Reader::new(p.data, p.native_start);
        let n = r.compact_index()?;
        if !(0..=256).contains(&n) {
            return Err(Error::Invalid(format!("font page count {n}")));
        }
        let mut pages = Vec::new();
        for _ in 0..n {
            let texture = r.compact_index()?;
            let g = r.compact_index()?;
            if !(0..=65536).contains(&g) {
                return Err(Error::Invalid(format!("glyph count {g}")));
            }
            let glyphs = (0..g)
                .map(|_| Ok(Glyph { start_u: r.i32()?, start_v: r.i32()?, u_size: r.i32()?, v_size: r.i32()? }))
                .collect::<Result<Vec<_>>>()?;
            pages.push(FontPage { texture, glyphs });
        }
        let characters_per_page = r.i32()?;
        if characters_per_page <= 0 || characters_per_page & (characters_per_page - 1) != 0 {
            return Err(Error::Invalid(format!("characters per page {characters_per_page}")));
        }
        if r.pos() != p.data.len() {
            return Err(Error::Invalid(format!("font has {} trailing bytes", p.data.len() as i64 - r.pos() as i64)));
        }
        let mut font = Font { pages, characters_per_page };
        font.fix_circumflex_a();
        Ok(font)
    }

    /// An Aerugo repair of the game's fonts (`docs/MODDING.md`, language packs): in its proportional fonts the glyphs
    /// of `â` (0xE2) and `Â` (0xC2) hold each other's picture: the lowercase one is as wide as the capitals `À`, `Á` and
    /// the capital as wide as the lowercase `à`, `á` (the menu, title, conversation and location fonts). English text
    /// never uses them; translations do. Swapped back where the widths show it; fixed-width fonts, where they cannot,
    /// stay as they are.
    fn fix_circumflex_a(&mut self) {
        let width = |f: &Font, c: u8| f.glyph(c).map(|(_, g)| g.u_size).filter(|&w| w > 0);
        let (Some(lo), Some(up), Some(lo_ref), Some(up_ref)) = (width(self, 0xE2), width(self, 0xC2), width(self, 0xE0), width(self, 0xC0)) else { return };
        if !(lo > lo_ref && up < up_ref && lo == up_ref && up == lo_ref) {
            return;
        }
        let per = self.characters_per_page as usize;
        let at = |c: usize| (c / per, c % per);
        let ((pl, il), (pu, iu)) = (at(0xE2), at(0xC2));
        let g_lo = self.pages[pl].glyphs[il];
        let g_up = self.pages[pu].glyphs[iu];
        // the page textures stay: a glyph is a rectangle on its page, so the two are swapped across pages too
        if pl == pu {
            self.pages[pl].glyphs.swap(il, iu);
        } else {
            let (t_lo, t_up) = (self.pages[pl].texture, self.pages[pu].texture);
            if t_lo != t_up {
                return;
            }
            self.pages[pl].glyphs[il] = g_up;
            self.pages[pu].glyphs[iu] = g_lo;
        }
    }

    /// The glyph for an 8-bit character code, if the font has one.
    pub fn glyph(&self, ch: u8) -> Option<(&FontPage, Glyph)> {
        let per = self.characters_per_page as usize;
        let page = self.pages.get(ch as usize / per)?;
        Some((page, *page.glyphs.get(ch as usize % per)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font(widths: &[(u8, i32)]) -> Font {
        let mut glyphs = vec![Glyph { start_u: 0, start_v: 0, u_size: 0, v_size: 10 }; 256];
        for &(c, w) in widths {
            glyphs[c as usize] = Glyph { start_u: c as i32, start_v: 0, u_size: w, v_size: 10 };
        }
        Font { pages: vec![FontPage { texture: 1, glyphs }], characters_per_page: 256 }
    }

    #[test]
    fn swapped_circumflex_a_glyphs_are_put_back() {
        // the game's FontMenuSmall: â as wide as the capitals, Â as the lowercase letters
        let mut f = font(&[(0xE0, 5), (0xE2, 6), (0xC0, 6), (0xC2, 5)]);
        f.fix_circumflex_a();
        assert_eq!((f.glyph(0xE2).unwrap().1.start_u, f.glyph(0xC2).unwrap().1.start_u), (0xC2, 0xE2));
        // already right, or a fixed-width font: left as it is
        for w in [[(0xE0, 5), (0xE2, 5), (0xC0, 6), (0xC2, 6)], [(0xE0, 7), (0xE2, 7), (0xC0, 7), (0xC2, 7)]] {
            let mut f = font(&w);
            f.fix_circumflex_a();
            assert_eq!(f.glyph(0xE2).unwrap().1.start_u, 0xE2);
        }
    }
}
