use std::collections::HashMap;
use std::sync::Mutex;
use zeroize::Zeroizing;

pub type Secret = Zeroizing<Vec<u8>>;

pub trait SecretStore: Send + Sync {
    fn get(&self, target: &str) -> anyhow::Result<Option<Secret>>;
    fn set(&self, target: &str, secret: &[u8]) -> anyhow::Result<()>;
    fn delete(&self, target: &str) -> anyhow::Result<bool>;
}

pub fn link_target(id: &str) -> String {
    format!("Nod/link/{id}")
}

#[derive(Default)]
pub struct MemoryStore {
    items: Mutex<HashMap<String, Vec<u8>>>,
}

impl SecretStore for MemoryStore {
    fn get(&self, target: &str) -> anyhow::Result<Option<Secret>> {
        Ok(self.items.lock().unwrap().get(target).map(|s| Zeroizing::new(s.clone())))
    }

    fn set(&self, target: &str, secret: &[u8]) -> anyhow::Result<()> {
        self.items.lock().unwrap().insert(target.to_string(), secret.to_vec());
        Ok(())
    }

    fn delete(&self, target: &str) -> anyhow::Result<bool> {
        Ok(self.items.lock().unwrap().remove(target).is_some())
    }
}
