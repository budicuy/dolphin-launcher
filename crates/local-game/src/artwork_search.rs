//! Artwork search across Steam Store (default) and SteamGridDB API v2 (optional BYO key).

use std::time::Duration;

use dolphin_domain::{
    ArtworkCandidate, ArtworkImageOption, ArtworkProviderKind, ArtworkSearchKind, BackendError,
};
use serde::Deserialize;

const SGDB_TIMEOUT: Duration = Duration::from_secs(6);
const STEAM_APPDETAILS_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_STEAM_CANDIDATES: usize = 8;
const MAX_STEAM_APPDETAILS_GAMES: usize = 2;
const MAX_STEAM_SCREENSHOTS_PER_GAME: usize = 3;
const MAX_SGDB_CANDIDATES: usize = 6;
const MAX_SGDB_IMAGE_GAMES: usize = 2;
const MAX_SGDB_IMAGES_PER_GAME: usize = 6;

/// Configurable base URLs for artwork search providers (overridable in offline tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtworkSearchEndpoints {
    pub steam_store_base: String,
    pub steam_cdn_base: String,
    pub steamgriddb_base: String,
}

impl Default for ArtworkSearchEndpoints {
    fn default() -> Self {
        Self {
            steam_store_base: "https://store.steampowered.com".to_string(),
            steam_cdn_base: "https://shared.fastly.steamstatic.com".to_string(),
            steamgriddb_base: "https://www.steamgriddb.com".to_string(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct SteamStoreSearchResponse {
    #[serde(default)]
    items: Vec<SteamStoreItem>,
}

#[derive(Debug, Deserialize)]
struct SteamStoreItem {
    id: u64,
    name: String,
    #[serde(default)]
    tiny_image: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SteamAppDetailsEnvelope {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    data: Option<SteamAppDetailsData>,
}

#[derive(Debug, Deserialize)]
struct SteamAppDetailsData {
    #[serde(default)]
    background_raw: Option<String>,
    #[serde(default)]
    screenshots: Vec<SteamScreenshot>,
}

#[derive(Debug, Deserialize)]
struct SteamScreenshot {
    #[serde(default)]
    path_thumbnail: String,
    #[serde(default)]
    path_full: String,
}

#[derive(Debug, Deserialize)]
struct SgdbAutocompleteResponse {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    data: Vec<SgdbGameItem>,
}

#[derive(Debug, Deserialize)]
struct SgdbGameItem {
    id: u64,
    name: String,
}

#[derive(Debug, Deserialize)]
struct SgdbMediaResponse {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    data: Vec<SgdbMediaItem>,
}

#[derive(Debug, Deserialize)]
struct SgdbMediaItem {
    url: String,
    #[serde(default)]
    thumb: Option<String>,
}

/// Searches game title candidates from Steam Store and optionally SteamGridDB.
/// SteamGridDB failures (401/429/timeout) degrade gracefully without failing the search
/// and never expose the API key.
pub async fn search_game_artwork(
    http: &reqwest::Client,
    query: &str,
    steamgriddb_api_key: Option<&str>,
    endpoints: &ArtworkSearchEndpoints,
) -> Result<Vec<ArtworkCandidate>, BackendError> {
    let trimmed = query.trim();
    if trimmed.chars().count() < 2 {
        return Ok(Vec::new());
    }

    let steam_items = fetch_steam_store_items(http, trimmed, endpoints).await?;
    let cdn_base = endpoints.steam_cdn_base.trim_end_matches('/');

    let mut candidates: Vec<ArtworkCandidate> = steam_items
        .into_iter()
        .map(|item| {
            let app_id = item.id.to_string();
            ArtworkCandidate {
                source: ArtworkProviderKind::SteamStore,
                external_id: app_id.clone(),
                title: item.name,
                icon_url: Some(format!(
                    "{cdn_base}/store_item_assets/steam/apps/{app_id}/library_600x900_2x.jpg"
                )),
                background_url: Some(format!(
                    "{cdn_base}/store_item_assets/steam/apps/{app_id}/page_bg_raw.jpg"
                )),
                thumbnail_url: item.tiny_image.filter(|s| !s.trim().is_empty()),
            }
        })
        .collect();

    if let Some(key) = normalized_api_key(steamgriddb_api_key)
        && let Some(sgdb_games) = fetch_sgdb_autocomplete(http, trimmed, key, endpoints).await
    {
        for game in sgdb_games.into_iter().take(MAX_SGDB_CANDIDATES) {
            let (icons_opt, heroes_opt) = tokio::join!(
                fetch_sgdb_media(http, game.id, ArtworkSearchKind::Icon, key, endpoints),
                fetch_sgdb_media(http, game.id, ArtworkSearchKind::Background, key, endpoints),
            );
            let first_icon = icons_opt.as_deref().and_then(|v| v.first());
            let first_hero = heroes_opt.as_deref().and_then(|v| v.first());

            let icon_url = first_icon
                .map(|m| m.url.trim().to_string())
                .filter(|s| !s.is_empty());
            let background_url = first_hero
                .map(|m| m.url.trim().to_string())
                .filter(|s| !s.is_empty());
            let thumbnail_url = first_icon
                .and_then(|m| m.thumb.as_deref())
                .or_else(|| first_hero.and_then(|m| m.thumb.as_deref()))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);

            candidates.push(ArtworkCandidate {
                source: ArtworkProviderKind::SteamGridDb,
                external_id: game.id.to_string(),
                title: game.name,
                icon_url,
                background_url,
                thumbnail_url,
            });
        }
    }

    Ok(candidates)
}

/// Searches selectable icon or background image options from Steam Store and optionally SteamGridDB.
pub async fn search_artwork_images(
    http: &reqwest::Client,
    query: &str,
    kind: ArtworkSearchKind,
    steamgriddb_api_key: Option<&str>,
    endpoints: &ArtworkSearchEndpoints,
) -> Result<Vec<ArtworkImageOption>, BackendError> {
    search_artwork_images_by_provider(http, query, kind, None, steamgriddb_api_key, endpoints).await
}

/// Searches selectable icon or background image options, optionally filtered to a single provider.
///
/// - `provider == None`: preserves legacy merged behavior (Steam Store + graceful SteamGridDB).
/// - `provider == Some(ArtworkProviderKind::SteamStore)`: queries Steam Store only.
/// - `provider == Some(ArtworkProviderKind::SteamGridDb)`: requires an API key and propagates
///   SteamGridDB auth (401/403) and network/rate-limit (429) errors without leaking the key.
pub async fn search_artwork_images_by_provider(
    http: &reqwest::Client,
    query: &str,
    kind: ArtworkSearchKind,
    provider: Option<ArtworkProviderKind>,
    steamgriddb_api_key: Option<&str>,
    endpoints: &ArtworkSearchEndpoints,
) -> Result<Vec<ArtworkImageOption>, BackendError> {
    let trimmed = query.trim();

    if provider == Some(ArtworkProviderKind::SteamGridDb) {
        let Some(key) = normalized_api_key(steamgriddb_api_key) else {
            return Err(BackendError::Validation(
                "SteamGridDB API key is required.".into(),
            ));
        };
        if trimmed.chars().count() < 2 {
            return Ok(Vec::new());
        }

        let sgdb_games = fetch_sgdb_autocomplete_strict(http, trimmed, key, endpoints).await?;
        let mut options = Vec::new();
        for game in sgdb_games.into_iter().take(MAX_SGDB_IMAGE_GAMES) {
            let media = fetch_sgdb_media_strict(http, game.id, kind, key, endpoints).await?;
            for item in media.into_iter().take(MAX_SGDB_IMAGES_PER_GAME) {
                let thumb = item
                    .thumb
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| item.url.clone());
                options.push(ArtworkImageOption {
                    source: ArtworkProviderKind::SteamGridDb,
                    image_url: item.url,
                    thumbnail_url: thumb,
                    label: format!("{} (SteamGridDB)", game.name),
                });
            }
        }
        return Ok(options);
    }

    if trimmed.chars().count() < 2 {
        return Ok(Vec::new());
    }

    let steam_items = fetch_steam_store_items(http, trimmed, endpoints).await?;
    let cdn_base = endpoints.steam_cdn_base.trim_end_matches('/');
    let mut options = Vec::new();

    let steam_top: Vec<SteamStoreItem> = steam_items.into_iter().take(6).collect();
    let appdetails_by_id: std::collections::HashMap<u64, SteamAppDetailsData> =
        if kind == ArtworkSearchKind::Background {
            let mut map = std::collections::HashMap::new();
            for item in steam_top.iter().take(MAX_STEAM_APPDETAILS_GAMES) {
                if let Some(details) = fetch_steam_appdetails_media(http, item.id, endpoints).await
                {
                    map.insert(item.id, details);
                }
            }
            map
        } else {
            std::collections::HashMap::new()
        };

    for item in steam_top {
        let app_id = item.id;
        match kind {
            ArtworkSearchKind::Background => {
                let details = appdetails_by_id.get(&app_id);
                let page_bg = details
                    .and_then(|d| d.background_raw.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| {
                        format!("{cdn_base}/store_item_assets/steam/apps/{app_id}/page_bg_raw.jpg")
                    });
                let hero =
                    format!("{cdn_base}/store_item_assets/steam/apps/{app_id}/library_hero.jpg");

                options.push(ArtworkImageOption {
                    source: ArtworkProviderKind::SteamStore,
                    image_url: page_bg.clone(),
                    thumbnail_url: page_bg,
                    label: format!("{} — Page BG", item.name),
                });

                if let Some(details) = details {
                    for (idx, ss) in details
                        .screenshots
                        .iter()
                        .filter(|s| !s.path_full.trim().is_empty())
                        .take(MAX_STEAM_SCREENSHOTS_PER_GAME)
                        .enumerate()
                    {
                        let full = ss.path_full.trim().to_string();
                        let thumb = if ss.path_thumbnail.trim().is_empty() {
                            full.clone()
                        } else {
                            ss.path_thumbnail.trim().to_string()
                        };
                        options.push(ArtworkImageOption {
                            source: ArtworkProviderKind::SteamStore,
                            image_url: full,
                            thumbnail_url: thumb,
                            label: format!("{} — Screenshot {}", item.name, idx + 1),
                        });
                    }
                }

                options.push(ArtworkImageOption {
                    source: ArtworkProviderKind::SteamStore,
                    image_url: hero.clone(),
                    thumbnail_url: hero,
                    label: format!("{} — Hero", item.name),
                });
            }
            ArtworkSearchKind::Icon => {
                let library_capsule_2x = format!(
                    "{cdn_base}/store_item_assets/steam/apps/{app_id}/library_600x900_2x.jpg"
                );
                let library_capsule_thumb = format!(
                    "{cdn_base}/store_item_assets/steam/apps/{app_id}/library_600x900.jpg"
                );
                let logo = format!("{cdn_base}/store_item_assets/steam/apps/{app_id}/logo.png");
                options.push(ArtworkImageOption {
                    source: ArtworkProviderKind::SteamStore,
                    image_url: library_capsule_2x,
                    thumbnail_url: library_capsule_thumb,
                    label: format!("{} — Cover", item.name),
                });
                options.push(ArtworkImageOption {
                    source: ArtworkProviderKind::SteamStore,
                    image_url: logo.clone(),
                    thumbnail_url: logo,
                    label: format!("{} — Logo", item.name),
                });
            }
        }
    }

    if provider.is_none()
        && let Some(key) = normalized_api_key(steamgriddb_api_key)
        && let Some(sgdb_games) = fetch_sgdb_autocomplete(http, trimmed, key, endpoints).await
    {
        for game in sgdb_games.into_iter().take(MAX_SGDB_IMAGE_GAMES) {
            if let Some(media) =
                fetch_sgdb_media(http, game.id, kind, key, endpoints).await
            {
                for item in media.into_iter().take(MAX_SGDB_IMAGES_PER_GAME) {
                    let thumb = item
                        .thumb
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| item.url.clone());
                    options.push(ArtworkImageOption {
                        source: ArtworkProviderKind::SteamGridDb,
                        image_url: item.url,
                        thumbnail_url: thumb,
                        label: format!("{} (SteamGridDB)", game.name),
                    });
                }
            }
        }
    }

    Ok(options)
}

fn normalized_api_key(key: Option<&str>) -> Option<&str> {
    key.map(str::trim).filter(|k| !k.is_empty())
}

async fn fetch_steam_store_items(
    http: &reqwest::Client,
    query: &str,
    endpoints: &ArtworkSearchEndpoints,
) -> Result<Vec<SteamStoreItem>, BackendError> {
    let base = endpoints.steam_store_base.trim_end_matches('/');
    let encoded = percent_encode_component(query);
    let url = format!("{base}/api/storesearch/?term={encoded}&l=english&cc=US");

    let resp = http
        .get(&url)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|err| BackendError::Network(format!("Steam Store search failed: {err}")))?;

    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "Steam Store search returned HTTP {}",
            resp.status()
        )));
    }

    let parsed: SteamStoreSearchResponse = resp
        .json()
        .await
        .map_err(|err| BackendError::Network(format!("Invalid Steam Store response: {err}")))?;

    Ok(parsed.items.into_iter().take(MAX_STEAM_CANDIDATES).collect())
}

async fn fetch_steam_appdetails_media(
    http: &reqwest::Client,
    app_id: u64,
    endpoints: &ArtworkSearchEndpoints,
) -> Option<SteamAppDetailsData> {
    let base = endpoints.steam_store_base.trim_end_matches('/');
    let url = format!("{base}/api/appdetails?appids={app_id}&filters=screenshots,background_raw");

    let resp = http
        .get(&url)
        .timeout(STEAM_APPDETAILS_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }

    let mut map: std::collections::HashMap<String, SteamAppDetailsEnvelope> =
        resp.json().await.ok()?;
    let env = map.remove(&app_id.to_string())?;
    if !env.success {
        return None;
    }
    env.data
}

fn map_sgdb_http_error(status: reqwest::StatusCode) -> BackendError {
    match status.as_u16() {
        401 | 403 => BackendError::Validation(
            "SteamGridDB API key is invalid or unauthorized. Please check your key in Settings."
                .into(),
        ),
        429 => BackendError::Network(
            "SteamGridDB rate limit reached. Please try again shortly.".into(),
        ),
        _ => BackendError::Network(format!("SteamGridDB returned HTTP {status}")),
    }
}

async fn fetch_sgdb_autocomplete_strict(
    http: &reqwest::Client,
    query: &str,
    api_key: &str,
    endpoints: &ArtworkSearchEndpoints,
) -> Result<Vec<SgdbGameItem>, BackendError> {
    let base = endpoints.steamgriddb_base.trim_end_matches('/');
    let encoded = percent_encode_component(query);
    let url = format!("{base}/api/v2/search/autocomplete/{encoded}");

    let resp = http
        .get(&url)
        .bearer_auth(api_key)
        .timeout(SGDB_TIMEOUT)
        .send()
        .await
        .map_err(|err| BackendError::Network(format!("SteamGridDB search failed: {err}")))?;

    if !resp.status().is_success() {
        return Err(map_sgdb_http_error(resp.status()));
    }

    let parsed: SgdbAutocompleteResponse = resp
        .json()
        .await
        .map_err(|err| BackendError::Network(format!("Invalid SteamGridDB response: {err}")))?;
    if !parsed.success {
        return Err(BackendError::Network(
            "SteamGridDB search returned an unsuccessful response.".into(),
        ));
    }
    Ok(parsed.data)
}

async fn fetch_sgdb_media_strict(
    http: &reqwest::Client,
    game_id: u64,
    kind: ArtworkSearchKind,
    api_key: &str,
    endpoints: &ArtworkSearchEndpoints,
) -> Result<Vec<SgdbMediaItem>, BackendError> {
    let base = endpoints.steamgriddb_base.trim_end_matches('/');
    let endpoint = match kind {
        ArtworkSearchKind::Icon => "icons",
        ArtworkSearchKind::Background => "heroes",
    };
    let url = format!("{base}/api/v2/{endpoint}/game/{game_id}");

    let resp = http
        .get(&url)
        .bearer_auth(api_key)
        .timeout(SGDB_TIMEOUT)
        .send()
        .await
        .map_err(|err| BackendError::Network(format!("SteamGridDB media fetch failed: {err}")))?;

    if !resp.status().is_success() {
        return Err(map_sgdb_http_error(resp.status()));
    }

    let parsed: SgdbMediaResponse = resp
        .json()
        .await
        .map_err(|err| BackendError::Network(format!("Invalid SteamGridDB response: {err}")))?;
    if !parsed.success {
        return Err(BackendError::Network(
            "SteamGridDB media fetch returned an unsuccessful response.".into(),
        ));
    }
    Ok(parsed.data)
}

async fn fetch_sgdb_autocomplete(
    http: &reqwest::Client,
    query: &str,
    api_key: &str,
    endpoints: &ArtworkSearchEndpoints,
) -> Option<Vec<SgdbGameItem>> {
    fetch_sgdb_autocomplete_strict(http, query, api_key, endpoints)
        .await
        .ok()
}

async fn fetch_sgdb_media(
    http: &reqwest::Client,
    game_id: u64,
    kind: ArtworkSearchKind,
    api_key: &str,
    endpoints: &ArtworkSearchEndpoints,
) -> Option<Vec<SgdbMediaItem>> {
    fetch_sgdb_media_strict(http, game_id, kind, api_key, endpoints)
        .await
        .ok()
}

fn percent_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for byte in input.as_bytes() {
        let is_unreserved =
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            out.push(*byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}
