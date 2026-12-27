use super::{Analysis, Elastic, Error, Loading, analyse};
use crate::Section;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// The dimensions and elastic constants, bit by bit, and the loading. The mesh is fixed.
type Key = ([u64; 7], Loading);

/// Keeps the analyses done, since the elastic buckling loads depend on the section and the
/// loading, not on the member.
#[derive(Debug, Default)]
pub struct Cache(Mutex<HashMap<Key, Arc<Analysis>>>);

impl Cache {
    pub fn analyse(
        &self,
        section: Section,
        elastic: Elastic,
        loading: Loading,
    ) -> Result<Arc<Analysis>, Error> {
        let [h, b, d, t, r] = section.dimensions();
        let key = (
            [h, b, d, t, r, elastic.e, elastic.nu].map(f64::to_bits),
            loading,
        );
        if let Some(found) = self.entries().get(&key) {
            return Ok(found.clone());
        }
        // Outside the lock, so that other sections do not wait for this one.
        let done = Arc::new(analyse(section, elastic, loading)?);
        self.entries().insert(key, done.clone());
        Ok(done)
    }

    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Arc<Analysis>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
