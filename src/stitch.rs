//! Scrolling capture: stitch successive frames of the same screen rect into one tall image.
//! Each row is reduced to a 16-bin brightness signature; a band from the upper part of the new
//! frame is located in the previous frame to find how far the content scrolled.
use image::RgbaImage;

const BINS: usize = 16;
type Sig = [u32; BINS];

pub struct Stitcher {
    pub out: RgbaImage,
    last: Vec<Sig>,
}

fn sigs(img: &RgbaImage) -> Vec<Sig> {
    let (w, h) = img.dimensions();
    let bin_w = (w as usize).div_ceil(BINS);
    (0..h)
        .map(|y| {
            let mut s = [0u32; BINS];
            for x in (0..w).step_by(2) {
                let p = img.get_pixel(x, y).0;
                s[x as usize / bin_w] += p[0] as u32 + p[1] as u32 + p[2] as u32;
            }
            s
        })
        .collect()
}

fn row_diff(a: &Sig, b: &Sig) -> u64 {
    a.iter().zip(b).map(|(x, y)| x.abs_diff(*y) as u64).sum()
}

impl Stitcher {
    pub fn new(first: RgbaImage) -> Self {
        let last = sigs(&first);
        Self { out: first, last }
    }

    /// Adds a frame; returns true if new content was appended.
    /// ponytail: only handles scrolling down; upward scrolls are ignored.
    pub fn push(&mut self, frame: RgbaImage) -> bool {
        let (w, h) = frame.dimensions();
        if w != self.out.width() || (h as usize) != self.last.len() || h < 40 {
            return false;
        }
        let s = sigs(&frame);
        let h = h as usize;
        // Band at 1/4 height: below most sticky headers; finds scrolls up to ~58% of the rect.
        let len = h / 6;
        let t0 = h / 4;
        let tpl = &s[t0..t0 + len];
        // Flat band (blank area) can't be located reliably: wait for texture.
        if tpl.iter().all(|r| row_diff(r, &tpl[0]) < 8 * w as u64) {
            return false;
        }
        let (mut best_y, mut best) = (t0, u64::MAX);
        for y in t0..=h - len {
            let d: u64 = (0..len).map(|i| row_diff(&self.last[y + i], &tpl[i])).sum();
            if d < best {
                (best_y, best) = (y, d);
            }
        }
        let dy = best_y - t0;
        // Reject weak matches (content jumped further than one band).
        let per_px = best as f64 / (len as f64 * w as f64 / 2.0 * 3.0);
        if dy == 0 || per_px > 12.0 {
            self.last = s;
            return false;
        }
        let old_h = self.out.height();
        let mut out = RgbaImage::new(w, old_h + dy as u32);
        image::imageops::replace(&mut out, &self.out, 0, 0);
        let fresh = image::imageops::crop_imm(&frame, 0, (h - dy) as u32, w, dy as u32).to_image();
        image::imageops::replace(&mut out, &fresh, 0, old_h as i64);
        self.out = out;
        self.last = s;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stitches_downward_scroll() {
        // Textured tall "page".
        let page = RgbaImage::from_fn(120, 1000, |x, y| {
            let v = ((x * 7 + y * 13) ^ (y * y / 7)) as u8;
            image::Rgba([v, v.wrapping_mul(3), (y % 251) as u8, 255])
        });
        let view = |off: u32| image::imageops::crop_imm(&page, 0, off, 120, 300).to_image();
        let mut st = Stitcher::new(view(0));
        for off in [0, 80, 80, 200, 330, 400] {
            st.push(view(off));
        }
        assert_eq!(st.out.height(), 700);
        assert_eq!(st.out, image::imageops::crop_imm(&page, 0, 0, 120, 700).to_image());
    }
}
