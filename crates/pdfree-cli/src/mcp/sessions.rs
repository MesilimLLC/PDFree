//! The documents a client has open, addressed by handle.

use pdfree_automation::{AutoError, AutomationSession};
use pdfree_protocol::{ERR_CANCELLED, ERR_LIMIT_EXCEEDED};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Cancelled-document handles kept per open-document slot. They are small —
/// a string and no engine — but they are the only entries that can outlive
/// their document, so they are what the second reserve check bounds.
const TOMBSTONE_SLOTS: usize = 4;

pub struct McpSessions {
    limit: usize,
    documents: Mutex<Documents>,
}

#[derive(Default)]
struct Documents {
    /// The number in the newest handle. Handles are never reused.
    last: u64,
    /// Documents being opened. They count against the limit, or simultaneous
    /// opens could pass it.
    opening: usize,
    /// `None` is a cancelled document: its engine is gone, and the handle stays
    /// so that using it says why.
    open: HashMap<String, Option<AutomationSession>>,
}

impl McpSessions {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            documents: Mutex::default(),
        }
    }

    /// Open a document with `open` and give it a handle.
    pub fn open(
        &self,
        open: impl FnOnce() -> Result<AutomationSession, AutoError>,
    ) -> Result<(String, AutomationSession), AutoError> {
        let reserved = self.reserve()?;
        let session = open()?;
        let mut documents = self.lock();
        documents.last += 1;
        let handle = format!("doc-{}", documents.last);
        documents.open.insert(handle.clone(), Some(session.clone()));
        // The insert makes the document count as live, so the reservation is
        // spent in the same critical section: left for the later drop, the
        // document would count against the limit twice in between, and a
        // concurrent open could be refused while capacity remains.
        reserved.spend(&mut documents);
        drop(documents);
        Ok((handle, session))
    }

    pub fn get(&self, handle: &str) -> Result<AutomationSession, AutoError> {
        match self.lock().open.get(handle) {
            Some(Some(session)) => Ok(session.clone()),
            Some(None) => Err(AutoError::new(
                ERR_CANCELLED,
                "this document was closed because an operation on it was cancelled; close the handle and open the file again",
                false,
            )),
            None => Err(unknown_handle()),
        }
    }

    /// Stop whatever the document is doing and forget its handle.
    pub fn close(&self, handle: &str) -> Result<(), AutoError> {
        // The guard ends with this statement: dropping a session waits for its
        // engine, which must not happen under the lock.
        let session = self.lock().open.remove(handle);
        match session {
            Some(Some(session)) => session.cancel(),
            Some(None) => {}
            None => return Err(unknown_handle()),
        }
        Ok(())
    }

    /// Release the engine of a cancelled document and keep its handle.
    pub fn retire(&self, handle: &str) {
        let session = self.lock().open.get_mut(handle).and_then(Option::take);
        drop(session);
    }

    pub fn cancel_all(&self) {
        for session in self.lock().open.values().flatten() {
            session.cancel();
        }
    }

    fn reserve(&self) -> Result<Reservation<'_>, AutoError> {
        let mut documents = self.lock();
        let live = documents.open.values().flatten().count() + documents.opening;
        if live >= self.limit {
            return Err(AutoError::new(
                ERR_LIMIT_EXCEEDED,
                format!(
                    "this server's limit of {} open documents is reached; close one first",
                    self.limit
                ),
                true,
            ));
        }
        // A cancelled document frees its place with its engine, but its
        // handle stays in the map so that using it says why. A client that
        // never closes would still grow that map without bound, so all
        // handles together — live, opening and dead — are capped too.
        if documents.open.len() + documents.opening >= self.limit * TOMBSTONE_SLOTS {
            return Err(AutoError::new(
                ERR_LIMIT_EXCEEDED,
                "too many documents are open or were never closed after cancellation; close the handles you no longer need",
                true,
            ));
        }
        documents.opening += 1;
        Ok(Reservation {
            sessions: self,
            armed: true,
        })
    }

    /// Held only for map operations, which leave the map valid at every step,
    /// so a poisoned lock is still safe to use.
    fn lock(&self) -> MutexGuard<'_, Documents> {
        self.documents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

struct Reservation<'a> {
    sessions: &'a McpSessions,
    armed: bool,
}

impl Reservation<'_> {
    /// Count the reservation as consumed by the insert that just happened,
    /// inside the same critical section. Only the failure paths drop it
    /// still armed.
    fn spend(mut self, documents: &mut Documents) {
        documents.opening -= 1;
        self.armed = false;
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.sessions.lock().opening -= 1;
        }
    }
}

fn unknown_handle() -> AutoError {
    AutoError::not_found("no open document has this handle; open the file with pdfree_open")
}
