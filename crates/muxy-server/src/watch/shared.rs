use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use muxy_protocol::{Message, ProjectId};

use super::DebouncedWatch;
use crate::ServerError;
use crate::connection::Connection;

#[derive(Clone)]
pub(crate) struct Shared<K: Clone + Eq + Hash = ProjectId>(Arc<Mutex<HashMap<K, Arc<Slot>>>>);

impl<K: Clone + Eq + Hash> Default for Shared<K> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

#[derive(Default)]
struct Slot {
    watch: Mutex<Option<DebouncedWatch>>,
    subscribers: Subscribers,
}

#[derive(Clone, Default)]
pub(crate) struct Subscribers(Arc<Mutex<Vec<Weak<Connection>>>>);

impl Subscribers {
    pub(crate) fn send(&self, message: &Message) {
        let mut connections = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        connections.retain(|connection| match connection.upgrade() {
            Some(connection) => {
                connection.push_control(message.clone());
                true
            }
            None => false,
        });
    }

    fn add(&self, connection: Weak<Connection>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(connection);
    }

    fn remove(&self, connection: &Weak<Connection>) -> bool {
        let mut connections = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(index) = connections
            .iter()
            .position(|other| other.ptr_eq(connection))
        {
            connections.swap_remove(index);
        }
        connections.retain(|other| other.strong_count() > 0);
        !connections.is_empty()
    }
}

pub(crate) struct Subscription<K: Clone + Eq + Hash = ProjectId> {
    shared: Shared<K>,
    key: K,
    slot: Arc<Slot>,
    connection: Weak<Connection>,
}

impl Subscription {
    pub(crate) fn project(&self) -> ProjectId {
        self.key
    }
}

impl<K: Clone + Eq + Hash> Shared<K> {
    pub(crate) fn subscribe(
        &self,
        key: K,
        connection: &Arc<Connection>,
        start: impl FnOnce(Subscribers) -> Result<Option<DebouncedWatch>, ServerError>,
    ) -> Result<Option<Subscription<K>>, ServerError> {
        loop {
            let slot = Arc::clone(self.slots().entry(key.clone()).or_default());
            let mut watch = slot.watch.lock().unwrap_or_else(PoisonError::into_inner);
            if !self.holds(&key, &slot) {
                continue;
            }
            if watch.is_none() {
                match start(slot.subscribers.clone()) {
                    Ok(Some(started)) => *watch = Some(started),
                    Ok(None) => {
                        self.forget(&key, &slot);
                        return Ok(None);
                    }
                    Err(error) => {
                        self.forget(&key, &slot);
                        return Err(error);
                    }
                }
            }
            let connection = Arc::downgrade(connection);
            slot.subscribers.add(Weak::clone(&connection));
            drop(watch);
            return Ok(Some(Subscription {
                shared: self.clone(),
                key,
                slot,
                connection,
            }));
        }
    }

    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<K, Arc<Slot>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn holds(&self, key: &K, slot: &Arc<Slot>) -> bool {
        self.slots()
            .get(key)
            .is_some_and(|held| Arc::ptr_eq(held, slot))
    }

    fn forget(&self, key: &K, slot: &Arc<Slot>) {
        let mut slots = self.slots();
        if slots.get(key).is_some_and(|held| Arc::ptr_eq(held, slot)) {
            slots.remove(key);
        }
    }

    #[cfg(test)]
    pub(crate) fn watching(&self) -> usize {
        self.slots().len()
    }
}

impl<K: Clone + Eq + Hash> Drop for Subscription<K> {
    fn drop(&mut self) {
        let stopped_watch = {
            let mut watch = self
                .slot
                .watch
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if self.slot.subscribers.remove(&self.connection) {
                None
            } else {
                self.shared.forget(&self.key, &self.slot);
                watch.take()
            }
        };
        drop(stopped_watch);
    }
}

impl<K: Clone + Eq + Hash> std::fmt::Debug for Shared<K> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Shared")
            .field("projects", &self.slots().len())
            .finish()
    }
}
