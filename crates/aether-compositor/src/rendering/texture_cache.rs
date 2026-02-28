use std::collections::HashMap;
use std::sync::Arc;

use crate::window_management::state::{BufferInfo, CompositorState};

#[derive(Debug, Clone)]
pub struct TextureEntry {
    pub revision: u64,
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub format: String,
    pub pixels: Arc<Vec<u8>>,
}

#[derive(Debug, Default)]
pub struct TextureCache {
    entries: HashMap<u64, TextureEntry>,
    total_uploads: u64,
}

impl TextureCache {
    pub fn sync_from_state(&mut self, snapshot: &CompositorState) -> usize {
        let mut uploaded = 0usize;

        for (surface_id, window) in &snapshot.windows {
            let Some(buffer) = &window.latest_buffer else {
                continue;
            };

            let should_upload = match self.entries.get(surface_id) {
                Some(existing) => existing.revision != buffer.revision,
                None => true,
            };

            if should_upload {
                self.upload(*surface_id, buffer);
                uploaded += 1;
            }
        }

        uploaded
    }

    pub fn total_uploads(&self) -> u64 {
        self.total_uploads
    }

    pub fn entry(&self, surface_id: u64) -> Option<&TextureEntry> {
        self.entries.get(&surface_id)
    }

    fn upload(&mut self, surface_id: u64, buffer: &BufferInfo) {
        let entry = TextureEntry {
            revision: buffer.revision,
            width: buffer.width,
            height: buffer.height,
            stride: buffer.stride,
            format: buffer.format.clone(),
            pixels: Arc::clone(&buffer.pixels),
        };
        self.entries.insert(surface_id, entry);
        self.total_uploads += 1;
    }
}
