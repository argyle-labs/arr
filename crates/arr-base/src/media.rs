//! The media facet for an acquiring *arr app: the titles every instance
//! monitors, upstream lookup for new titles, and this app's partial
//! [`MediaUnit`] view keyed by external ids for cross-backend convergence.

use plugin_toolkit::media::{
    MediaBackend, MediaCapability, MediaError, MediaIdentity, MediaItem, MediaType, MediaUnit,
};

use crate::LibraryEntry;
use crate::app::ArrApp;

pub struct ArrMedia {
    app: ArrApp,
    media_type: MediaType,
}

impl ArrMedia {
    pub fn new(app: ArrApp, media_type: MediaType) -> Self {
        Self { app, media_type }
    }

    async fn libraries(&self) -> Result<Vec<(String, Vec<LibraryEntry>)>, MediaError> {
        let mut out = Vec::new();
        for (name, client) in self.app.instances().await.map_err(MediaError::Transport)? {
            let entries = client
                .map_err(MediaError::Transport)?
                .library()
                .await
                .map_err(|e| MediaError::Transport(e.to_string()))?;
            out.push((name, entries));
        }
        Ok(out)
    }

    fn unit(&self, entry: LibraryEntry) -> MediaUnit {
        let ids = [
            ("tvdb", entry.tvdb_id.map(|i| i.to_string())),
            ("tmdb", entry.tmdb_id.map(|i| i.to_string())),
            ("imdb", entry.imdb_id),
            ("musicbrainz", entry.foreign_artist_id),
            ("goodreads", entry.foreign_author_id),
        ];
        let identity = ids.into_iter().fold(
            MediaIdentity {
                title: entry.title,
                year: entry.year,
                external_ids: Vec::new(),
                series: None,
            },
            |identity, (source, id)| match id {
                Some(id) => identity.with_external_id(source, &id, self.media_type),
                None => identity,
            },
        );
        MediaUnit {
            media_type: self.media_type,
            identity,
            variants: Vec::new(),
            sources: Vec::new(),
            downloaded_by: vec![self.app.provider.to_owned()],
            served_by: Vec::new(),
        }
    }
}

fn status(entry: &LibraryEntry) -> Option<String> {
    match (entry.has_file, entry.monitored) {
        (Some(true), _) => Some("downloaded".to_owned()),
        (_, Some(true)) => Some("wanted".to_owned()),
        (_, Some(false)) => Some("unmonitored".to_owned()),
        _ => None,
    }
}

#[plugin_toolkit::orca_async]
impl MediaBackend for ArrMedia {
    fn name(&self) -> &str {
        self.app.provider
    }

    fn media_type(&self) -> MediaType {
        self.media_type
    }

    fn capabilities(&self) -> Vec<MediaCapability> {
        vec![
            MediaCapability::DownloadedBy,
            MediaCapability::List,
            MediaCapability::Search,
            MediaCapability::Units,
        ]
    }

    fn endpoint(&self) -> String {
        String::new()
    }

    async fn list(&self) -> Result<Vec<MediaItem>, MediaError> {
        Ok(self
            .libraries()
            .await?
            .into_iter()
            .flat_map(|(name, entries)| {
                entries.into_iter().map(move |e| MediaItem {
                    id: format!("{name}:{}", e.id.unwrap_or_default()),
                    status: status(&e),
                    title: e.title,
                    path: e.path,
                })
            })
            .collect())
    }

    async fn search(&self, query: &str) -> Result<Vec<MediaItem>, MediaError> {
        let name = (self.app.names)()
            .map_err(MediaError::Transport)?
            .into_iter()
            .min()
            .ok_or_else(|| {
                MediaError::NotFound(format!("no enabled {} endpoint", self.app.provider))
            })?;
        let client = (self.app.connect)(name)
            .await
            .map_err(MediaError::Transport)?;
        let found = client
            .lookup(query)
            .await
            .map_err(|e| MediaError::Transport(e.to_string()))?;
        Ok(found
            .into_iter()
            .map(|e| MediaItem {
                id: self
                    .unit(e.clone())
                    .identity
                    .external_ids
                    .first()
                    .map(|x| format!("{}:{}", x.source, x.id))
                    .unwrap_or_default(),
                status: status(&e),
                title: e.title,
                path: e.path,
            })
            .collect())
    }

    async fn units(&self) -> Result<Vec<MediaUnit>, MediaError> {
        Ok(self
            .libraries()
            .await?
            .into_iter()
            .flat_map(|(_, entries)| entries)
            .map(|e| self.unit(e))
            .collect())
    }
}
