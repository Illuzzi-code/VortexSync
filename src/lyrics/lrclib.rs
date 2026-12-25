//! Cliente HTTP para LRCLIB (https://lrclib.net): `/api/get`, `/api/search` y selección
//! inteligente de candidatos con preferencia por letras sincronizadas.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub const DEFAULT_BASE_URL: &str = "https://lrclib.net";
pub const USER_AGENT: &str = concat!(
    "VortexSync/",
    env!("CARGO_PKG_VERSION"),
    " (reproductor de escritorio; https://github.com/vortexsync/vortexsync)"
);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct LrclibRecord {
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(rename = "trackName", default)]
    pub track_name: Option<String>,
    #[serde(rename = "artistName", default)]
    pub artist_name: Option<String>,
    #[serde(rename = "albumName", default)]
    pub album_name: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub instrumental: Option<bool>,
    #[serde(rename = "plainLyrics", default)]
    pub plain_lyrics: Option<String>,
    #[serde(rename = "syncedLyrics", default)]
    pub synced_lyrics: Option<String>,
}

impl LrclibRecord {
    pub fn title(&self) -> &str {
        self.track_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Sin título")
    }

    pub fn artist(&self) -> &str {
        self.artist_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Artista desconocido")
    }

    pub fn has_synced(&self) -> bool {
        self.synced_lyrics
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    }

    pub fn has_plain(&self) -> bool {
        self.plain_lyrics
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    }

    pub fn has_lyrics(&self) -> bool {
        self.has_synced() || self.has_plain()
    }

    pub fn is_instrumental(&self) -> bool {
        self.instrumental.unwrap_or(false)
    }

    pub fn duration_ms(&self) -> i64 {
        self.duration
            .filter(|d| d.is_finite() && *d > 0.0)
            .map(|d| (d * 1000.0).round() as i64)
            .unwrap_or(0)
    }

    pub fn label(&self) -> String {
        let album = self
            .album_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let dur = self
            .duration
            .filter(|d| d.is_finite() && *d > 0.0)
            .map(|d| crate::util::fmt_time(d))
            .unwrap_or_else(|| "--:--".to_string());
        match album {
            Some(a) => format!("{} — {} · {} · {}", self.title(), self.artist(), a, dur),
            None => format!("{} — {} · {}", self.title(), self.artist(), dur),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LrclibError {
    #[error("error de red: {0}")]
    Network(String),
    #[error("HTTP {status}: {body}")]
    Http { status: u16, body: String },
    #[error("respuesta JSON inválida: {0}")]
    Json(String),
}

#[derive(Clone)]
pub struct LrclibClient {
    http: reqwest::Client,
    base_url: String,
}

impl LrclibClient {
    pub fn new() -> Result<Self, LrclibError> {
        Self::with_base_url(DEFAULT_BASE_URL)
    }

    pub fn with_base_url(base_url: &str) -> Result<Self, LrclibError> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|e| LrclibError::Network(e.to_string()))?;
        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Option<T>, LrclibError> {
        let url = format!("{}{}", self.base_url, path);
        let response = self
            .http
            .get(&url)
            .query(query)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    LrclibError::Network("tiempo de espera agotado".to_string())
                } else {
                    LrclibError::Network(e.to_string())
                }
            })?;
        let status = response.status();
        if status.as_u16() == 404 {
            return Ok(None);
        }
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            let body: String = body.chars().take(240).collect();
            return Err(LrclibError::Http {
                status: status.as_u16(),
                body,
            });
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|e| LrclibError::Network(e.to_string()))?;
        let value = serde_json::from_slice::<T>(&bytes)
            .map_err(|e| LrclibError::Json(e.to_string()))?;
        Ok(Some(value))
    }

    /// `GET /api/get` con metadatos exactos. Devuelve `Ok(None)` si LRCLIB responde 404.
    pub async fn get_exact(
        &self,
        artist: &str,
        track: &str,
        album: Option<&str>,
        duration_secs: Option<f64>,
    ) -> Result<Option<LrclibRecord>, LrclibError> {
        let artist = artist.trim();
        let track = track.trim();
        if artist.is_empty() || track.is_empty() {
            return Ok(None);
        }
        let mut query: Vec<(&str, String)> = vec![
            ("artist_name", artist.to_string()),
            ("track_name", track.to_string()),
        ];
        if let Some(album) = album.map(str::trim).filter(|a| !a.is_empty()) {
            query.push(("album_name", album.to_string()));
        }
        if let Some(d) = duration_secs.filter(|d| d.is_finite() && *d > 0.0) {
            query.push(("duration", format!("{}", d.round() as i64)));
        }
        self.get_json::<LrclibRecord>("/api/get", &query).await
    }

    /// `GET /api/search?q=...`
    pub async fn search(&self, query: &str) -> Result<Vec<LrclibRecord>, LrclibError> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let params = [("q", q.to_string())];
        Ok(self
            .get_json::<Vec<LrclibRecord>>("/api/search", &params)
            .await?
            .unwrap_or_default())
    }

    /// `GET /api/search?track_name=...&artist_name=...`
    pub async fn search_track(
        &self,
        artist: &str,
        track: &str,
    ) -> Result<Vec<LrclibRecord>, LrclibError> {
        let mut params: Vec<(&str, String)> = Vec::new();
        if !track.trim().is_empty() {
            params.push(("track_name", track.trim().to_string()));
        }
        if !artist.trim().is_empty() {
            params.push(("artist_name", artist.trim().to_string()));
        }
        if params.is_empty() {
            return Ok(Vec::new());
        }
        Ok(self
            .get_json::<Vec<LrclibRecord>>("/api/search", &params)
            .await?
            .unwrap_or_default())
    }

    /// Búsqueda completa: intenta `/api/get`, cae a `/api/search` y elige el mejor candidato.
    pub async fn lookup(
        &self,
        artist: &str,
        track: &str,
        album: Option<&str>,
        duration_secs: Option<f64>,
    ) -> Result<Option<LrclibRecord>, LrclibError> {
        let artist = artist.trim();
        let track = track.trim();
        if artist.is_empty() && track.is_empty() {
            return Ok(None);
        }

        if !artist.is_empty() && !track.is_empty() {
            if let Some(record) = self.get_exact(artist, track, album, duration_secs).await? {
                if record.has_lyrics() || record.is_instrumental() {
                    return Ok(Some(record));
                }
            }
            // Fallback 1: búsqueda estructurada por track_name + artist_name.
            let candidates = self.search_track(artist, track).await?;
            if let Some(best) = pick_best(&candidates, track, artist, duration_secs) {
                return Ok(Some(best));
            }
            // Fallback 2: búsqueda libre.
            let candidates = self.search(&format!("{artist} {track}")).await?;
            if let Some(best) = pick_best(&candidates, track, artist, duration_secs) {
                return Ok(Some(best));
            }
            return Ok(None);
        }

        // Sin artista o sin título: búsqueda libre.
        let q = if track.is_empty() { artist } else { track };
        let candidates = self.search(q).await?;
        Ok(pick_best(&candidates, track, artist, duration_secs))
    }
}

fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_lowercase())
        .collect()
}

fn dice(a: &[String], b: &[String]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut hits = 0usize;
    let mut used = vec![false; b.len()];
    for ta in a {
        if let Some(pos) = b
            .iter()
            .enumerate()
            .find(|(i, tb)| !used[*i] && *tb == ta)
            .map(|(i, _)| i)
        {
            used[pos] = true;
            hits += 1;
        }
    }
    (2.0 * hits as f64) / ((a.len() + b.len()) as f64)
}

/// Puntúa candidatos de LRCLIB y devuelve el mejor match con letras (o instrumental).
pub fn pick_best(
    records: &[LrclibRecord],
    track: &str,
    artist: &str,
    duration_secs: Option<f64>,
) -> Option<LrclibRecord> {
    let title_query = tokens(track);
    let artist_query = tokens(artist);
    let has_artist = !artist_query.is_empty();

    let mut scored: Vec<(f64, f64, bool, &LrclibRecord)> = Vec::new();
    for rec in records {
        if !(rec.has_lyrics() || rec.is_instrumental()) {
            continue;
        }
        let title_sim = if title_query.is_empty() {
            0.0
        } else {
            dice(&title_query, &tokens(rec.title()))
        };
        let artist_sim = if has_artist {
            dice(&artist_query, &tokens(rec.artist()))
        } else {
            0.0
        };
        let (w_title, w_artist) = if has_artist { (0.55, 0.30) } else { (0.85, 0.0) };
        let mut score = title_sim * w_title + artist_sim * w_artist;
        if rec.has_synced() {
            score += 0.25;
        } else if rec.has_plain() {
            score += 0.05;
        }
        if rec.is_instrumental() {
            score += 0.05;
        }
        let dur_diff = match (duration_secs.filter(|d| *d > 0.0), rec.duration.filter(|d| *d > 0.0)) {
            (Some(q), Some(r)) => {
                let diff = (q - r).abs();
                if diff <= 2.0 {
                    score += 0.25;
                } else if diff <= 5.0 {
                    score += 0.15;
                } else if diff <= 10.0 {
                    score += 0.05;
                } else if diff > 15.0 {
                    score -= 0.25;
                }
                diff
            }
            _ => 999.0,
        };
        scored.push((score, dur_diff, rec.has_synced(), rec));
    }

    scored.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.1.total_cmp(&b.1))
            .then_with(|| b.2.cmp(&a.2))
    });
    scored.first().map(|(_, _, _, rec)| (*rec).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(title: &str, artist: &str, dur: f64, synced: bool, plain: bool) -> LrclibRecord {
        LrclibRecord {
            id: Some(1),
            track_name: Some(title.to_string()),
            artist_name: Some(artist.to_string()),
            album_name: None,
            duration: Some(dur),
            instrumental: Some(false),
            plain_lyrics: if plain { Some("letra".into()) } else { None },
            synced_lyrics: if synced { Some("[00:01.00]letra".into()) } else { None },
        }
    }

    #[test]
    fn pick_best_prefers_synced_and_close_match() {
        let records = vec![
            rec("Never Gonna Give You Up", "Rick Astley", 213.0, false, true),
            rec("Never Gonna Give You Up", "Rick Astley", 214.0, true, true),
            rec("Never Gonna Give You Up (Live)", "Some Cover Band", 250.0, true, true),
            rec("Totally Different", "Other", 213.0, true, true),
        ];
        let best = pick_best(&records, "Never Gonna Give You Up", "Rick Astley", Some(213.0)).expect("match");
        assert_eq!(best.artist(), "Rick Astley");
        assert_eq!(best.duration, Some(214.0));
        assert!(best.has_synced());
    }

    #[test]
    fn pick_best_ignores_records_without_lyrics() {
        let mut empty = rec("Song", "Artist", 100.0, false, false);
        empty.instrumental = Some(false);
        assert!(pick_best(&[empty], "Song", "Artist", Some(100.0)).is_none());
    }

    #[test]
    fn pick_best_returns_instrumental() {
        let mut inst = rec("Song", "Artist", 100.0, false, false);
        inst.instrumental = Some(true);
        let best = pick_best(&[inst], "Song", "Artist", Some(100.0)).expect("instrumental");
        assert!(best.is_instrumental());
    }

    #[test]
    fn record_label_and_badges() {
        let r = rec("Song", "Artist", 65.0, true, true);
        assert!(r.has_synced());
        assert!(r.has_lyrics());
        assert_eq!(r.duration_ms(), 65_000);
        assert!(r.label().contains("Song — Artist"));
        let back = serde_json::from_str::<LrclibRecord>(
            r#"{"id":7,"trackName":"T","artistName":"A","plainLyrics":"p","syncedLyrics":null}"#,
        )
        .expect("json");
        assert!(back.has_plain());
        assert!(!back.has_synced());
        assert_eq!(back.duration_ms(), 0);
    }
}
