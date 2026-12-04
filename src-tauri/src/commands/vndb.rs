use crate::{
    commands::cmd_result::CmdResult,
    services::vndb::{Vndb, VndbGame, VndbLookupResult},
};
use log::{debug, error, info};

#[tauri::command]
// Do I even need to do the deserialize / serialize thing or return the json as-is?
pub async fn fetch_vn_info(key: String) -> CmdResult<Vec<VndbGame>> {
    info!("Fetching VN info for key: {}", key);
    debug!("Starting VNDB API request for: {}", key);

    match Vndb::get_vn_info(&key).await {
        Ok(games) => {
            info!(
                "Successfully fetched {} VN(s) for key: {}",
                games.len(),
                key
            );
            debug!("VN data retrieved successfully from VNDB API");
            Ok(games)
        }
        Err(e) => {
            error!("Failed to fetch VN info for key '{}': {}", key, e);
            Err(e.into())
        }
    }
}

#[tauri::command]
pub async fn fetch_vn_by_id(vn_id: String) -> CmdResult<Option<VndbLookupResult>> {
    let trimmed = vn_id.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let normalized = trimmed
        .strip_prefix("https://vndb.org/")
        .or_else(|| trimmed.strip_prefix("http://vndb.org/"))
        .unwrap_or(trimmed)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(trimmed)
        .to_ascii_lowercase();
    let result = Vndb::get_vn_by_id(&normalized).await?;
    Ok(result)
}
