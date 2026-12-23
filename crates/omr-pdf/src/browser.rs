//! Plain exports for the browser, see `web/pdf.js` for the calling side.

use crate::Document;
use std::cell::RefCell;

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OPEN: RefCell<Option<Document>> = const { RefCell::new(None) };
    /// Pixels of a page or the text of an error.
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Makes room for the file and returns its address.
#[unsafe(no_mangle)]
pub extern "C" fn pdf_input(len: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|p| {
        *p = vec![0; len];
        p.as_mut_ptr()
    })
}

/// Opens the file written to [`pdf_input`] and returns the number of pages. If that is 0, the reason is at
/// [`pdf_output`].
#[unsafe(no_mangle)]
pub extern "C" fn pdf_open() -> usize {
    match Document::open(INPUT.take()) {
        Ok(document) => {
            let pages = document.pages();
            OPEN.set(Some(document));
            pages
        }
        Err(e) => {
            OPEN.set(None);
            OUTPUT.set(e.into_bytes());
            0
        }
    }
}

/// Draws a page and returns its width, or 0 if that is not possible. The gray pixels are at [`pdf_output`].
#[unsafe(no_mangle)]
pub extern "C" fn pdf_page(index: usize) -> u32 {
    let image = OPEN.with_borrow(|d| d.as_ref().and_then(|d| d.page(index)));
    let width = image.as_ref().map_or(0, |i| i.width());
    OUTPUT.set(image.map(|i| i.into_raw()).unwrap_or_default());
    width
}

#[unsafe(no_mangle)]
pub extern "C" fn pdf_output() -> *const u8 {
    OUTPUT.with_borrow(|o| o.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn pdf_output_length() -> usize {
    OUTPUT.with_borrow(|o| o.len())
}
