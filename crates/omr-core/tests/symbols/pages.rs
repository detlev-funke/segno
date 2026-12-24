//! The synthetic pages in all distortions. Several tests look at the same results, so each page is read only once.

use omr_core::recognize;
use omr_testkit::{CASES, Page, load};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

type Results = HashMap<(String, String), Arc<OnceLock<Arc<omr_core::Page>>>>;

static RESULTS: Mutex<Option<Results>> = Mutex::new(None);

/// The page with its truth and what is recognized on it.
pub fn read(name: &str, case: &str) -> (Page, Arc<omr_core::Page>) {
    let (_, distort) = CASES.iter().find(|c| c.0 == case).expect("unknown distortion");
    let page = distort(load(name));
    let result = {
        let mut all = RESULTS.lock().unwrap();
        let key = (name.to_owned(), case.to_owned());
        all.get_or_insert_default().entry(key).or_default().clone()
    };
    let result = result.get_or_init(|| Arc::new(recognize(&page.image))).clone();
    (page, result)
}
