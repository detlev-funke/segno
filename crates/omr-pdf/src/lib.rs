//! Pages of PDF files as gray images, on every platform including the browser.
//!
//! Most sheet music in PDF files is a scan, so everything goes through the same recognition as a photo.

mod browser;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use image::GrayImage;

/// Staves then have a line distance of about 14 pixels. Coarser scans are enlarged with soft edges.
const DPI: f32 = 200.0;
const MAX_SIDE: f32 = 3500.0;

pub struct Document(Pdf);

impl Document {
    pub fn open(file: Vec<u8>) -> Result<Self, String> {
        match Pdf::new(file) {
            Ok(pdf) if pdf.pages().is_empty() => Err("the PDF has no pages".into()),
            Ok(pdf) => Ok(Self(pdf)),
            Err(LoadPdfError::Decryption(_)) => Err("the PDF is protected with a password".into()),
            Err(LoadPdfError::Invalid) => Err("the PDF is damaged".into()),
        }
    }

    pub fn pages(&self) -> usize {
        self.0.pages().len()
    }

    /// The page as it is displayed, on white paper.
    pub fn page(&self, index: usize) -> Option<GrayImage> {
        let page = self.0.pages().get(index)?;
        let (width, height) = page.render_dimensions();
        let scale = (DPI / 72.0).min(MAX_SIDE / width.max(height).max(1.0));
        let pixels = render(
            page,
            &RenderCache::new(),
            &InterpreterSettings::default(),
            &RenderSettings {
                force_image_interpolation: true,
                ..RenderSettings::default()
            },
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        );
        let gray = pixels.data().iter().map(|p| {
            // The paper is opaque, so the colors do not have to be divided by the transparency.
            let [r, g, b] = [p.r, p.g, p.b].map(u32::from);
            ((r * 54 + g * 183 + b * 19) >> 8) as u8
        });
        GrayImage::from_raw(pixels.width().into(), pixels.height().into(), gray.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of 1 x 2 inches with a black rectangle in the lower left quarter.
    fn sample() -> Vec<u8> {
        let content = "0 0 36 72 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 72 144] /Contents 4 0 R /Resources << >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        ];
        let mut out = "%PDF-1.4\n".to_string();
        let mut offsets = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out += &format!("{} 0 obj\n{object}\nendobj\n", i + 1);
        }
        let xref = out.len();
        out += &format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
        offsets.iter().for_each(|o| out += &format!("{o:010} 00000 n \n"));
        out += &format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        );
        out.into_bytes()
    }

    #[test]
    fn pages_become_images() {
        let document = Document::open(sample()).unwrap();
        assert_eq!(document.pages(), 1);
        let page = document.page(0).unwrap();
        assert_eq!(page.dimensions(), (200, 400));
        let at = |x, y| page.get_pixel(x, y)[0];
        assert_eq!((at(50, 300), at(150, 300), at(50, 100)), (0, 255, 255));
        assert!(document.page(1).is_none());
    }

    #[test]
    fn other_files_are_rejected() {
        assert!(Document::open(b"not a PDF".to_vec()).is_err());
    }
}
