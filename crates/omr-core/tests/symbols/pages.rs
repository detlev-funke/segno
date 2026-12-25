//! The synthetic pages in all distortions, also those of [`HARDER`]. Several tests look at the same results, so each page is read only once.

use omr_core::recognize;
use omr_testkit::{CASES, HARDER, Page, load, load_real};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

type Results = HashMap<(String, String), Arc<OnceLock<Arc<omr_core::Page>>>>;

static RESULTS: Mutex<Option<Results>> = Mutex::new(None);

/// A verified real page
pub struct Real {
    pub name: String,
    pub page: Page,
    result: OnceLock<omr_core::Page>,
}

impl Real {
    /// What is recognized on it
    pub fn result(&self) -> &omr_core::Page {
        self.result.get_or_init(|| recognize(&self.page.image))
    }
}

/// None without the private pages
pub fn real() -> &'static [Real] {
    static REAL: OnceLock<Vec<Real>> = OnceLock::new();
    let new = |(name, page)| Real {
        name,
        page,
        result: OnceLock::new(),
    };
    REAL.get_or_init(|| load_real().into_iter().map(new).collect())
}

/// The page with its truth and what is recognized on it.
pub fn read(name: &str, case: &str) -> (Page, Arc<omr_core::Page>) {
    let (_, distort) = CASES
        .iter()
        .chain(&HARDER)
        .find(|c| c.0 == case)
        .expect("known distortion");
    let page = distort(load(name));
    let result = {
        let mut all = RESULTS.lock().unwrap();
        let key = (name.to_owned(), case.to_owned());
        all.get_or_insert_default().entry(key).or_default().clone()
    };
    let result = result.get_or_init(|| Arc::new(recognize(&page.image))).clone();
    (page, result)
}
