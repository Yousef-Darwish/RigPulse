//! Portrait covers for games whose launcher keeps none on disk (Riot, Xbox, Epic, ...), downloaded once the way
//! Hone does and kept in `<data>\art` as `<source>-<name>.jpg`. Steam games come from Steam's image server by app
//! id; other games from the Microsoft Store catalogue, matched by exact title. Only the game's name or Steam id
//! is sent. This runs in the window, on a background thread; the collector never goes online.
//! A game with no cover found gets a `.none` marker and is tried again after 30 days.

use rigpulse_common::library::{self, Game};
use std::path::Path;
use std::time::{Duration, SystemTime};

const RETRY_AFTER: Duration = Duration::from_secs(30 * 86_400);

/// Downloads the covers that are missing. Returns how many were saved.
pub fn fetch_missing(games: &[Game]) -> usize {
    let dir = library::art_dir();
    let _ = std::fs::create_dir_all(&dir);
    let mut saved = 0;
    for g in games.iter().filter(|g| g.art_kind != "cover") {
        let key = library::cover_key(g);
        let (file, none) = (dir.join(format!("{key}.jpg")), dir.join(format!("{key}.none")));
        if file.is_file() || tried_recently(&none) {
            continue;
        }
        match cover_url(g).and_then(|url| match url {
            Some(u) => http_get(&u),
            None => Ok(None),
        }) {
            Ok(Some(bytes)) => match save_cover(&bytes, &file) {
                Ok(()) => {
                    let _ = std::fs::remove_file(&none);
                    saved += 1;
                }
                // Not an image: treat as no cover. A disk error is left to retry next time.
                Err(e) if e.starts_with("image:") => {
                    let _ = std::fs::write(&none, b"");
                }
                Err(_) => {}
            },
            // No cover exists for this game: don't ask again for a while.
            Ok(None) => {
                let _ = std::fs::write(&none, b"");
            }
            // Offline or the server failed: try again next time the window opens.
            Err(_) => {}
        }
    }
    saved
}

fn tried_recently(marker: &Path) -> bool {
    std::fs::metadata(marker)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < RETRY_AFTER)
}

/// Where the cover image is, or None if the game has none.
fn cover_url(g: &Game) -> Result<Option<String>, String> {
    if !g.steam_appid.is_empty() {
        return Ok(Some(format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{}/library_600x900.jpg", g.steam_appid)));
    }
    let query = format!(
        "https://displaycatalog.mp.microsoft.com/v7.0/productFamilies/autosuggest?market=US&languages=en-US&query={}&productFamilyNames=Games,Apps",
        url_encode(&g.name)
    );
    let Some(found) = http_get(&query)? else { return Ok(None) };
    let Some(id) = store_product_id(&found, &g.name) else { return Ok(None) };
    let product = format!("https://displaycatalog.mp.microsoft.com/v7.0/products?bigIds={id}&market=US&languages=en-US");
    let Some(details) = http_get(&product)? else { return Ok(None) };
    Ok(store_poster_url(&details))
}

/// Letters and digits only, lower case: "Overcooked!™ All You Can Eat" and "overcooked all you can eat" match.
fn norm_title(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The Store product whose title is exactly the game's name (search results also hold DLC and look-alikes).
fn store_product_id(search_json: &[u8], name: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(search_json).ok()?;
    let want = norm_title(name);
    v["Results"]
        .as_array()?
        .iter()
        .filter_map(|family| family["Products"].as_array())
        .flatten()
        .find(|p| p["Title"].as_str().is_some_and(|t| norm_title(t) == want))
        .and_then(|p| p["ProductId"].as_str())
        .map(str::to_string)
}

/// The product's portrait "Poster" image, resized by the Store's image server to card size.
fn store_poster_url(product_json: &[u8]) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(product_json).ok()?;
    let uri = v["Products"][0]["LocalizedProperties"][0]["Images"]
        .as_array()?
        .iter()
        .find(|i| i["ImagePurpose"] == "Poster")?["Uri"]
        .as_str()?;
    let uri = if uri.starts_with("//") { format!("https:{uri}") } else { uri.to_string() };
    Some(format!("{uri}?w=600&h=900&format=jpg&q=85"))
}

fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// Checks the bytes are a real image, shrinks it to card size and writes it as JPEG (via a temporary file, so a
/// half-written cover is never picked up).
fn save_cover(bytes: &[u8], file: &Path) -> Result<(), String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("image: {e}"))?.thumbnail(600, 900).to_rgb8();
    let tmp = file.with_extension("jpg.tmp");
    img.save_with_format(&tmp, image::ImageFormat::Jpeg).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, file).map_err(|e| e.to_string())
}

/// HTTPS GET with Windows' own WinINet (system proxy settings, no extra libraries).
/// Ok(None) = 404/410 (nothing there); Err = offline or another failure.
fn http_get(url: &str) -> Result<Option<Vec<u8>>, String> {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Networking::WinInet::*;
    const MAX: usize = 10 << 20;
    unsafe {
        let net = InternetOpenW(w!("RigPulse"), INTERNET_OPEN_TYPE_PRECONFIG.0, PCWSTR::null(), PCWSTR::null(), 0);
        if net.is_null() {
            return Err("no internet session".into());
        }
        let flags = INTERNET_FLAG_SECURE | INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_CACHE_WRITE;
        let req = InternetOpenUrlW(net, &HSTRING::from(url), None, flags, None);
        if req.is_null() {
            let _ = InternetCloseHandle(net);
            return Err("request failed (offline?)".into());
        }
        let (mut status, mut len) = (0u32, 4u32);
        let _ = HttpQueryInfoW(req, HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER, Some(&mut status as *mut u32 as *mut _), &mut len, None);
        let mut body = Vec::new();
        if status == 200 {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let mut n = 0u32;
                if InternetReadFile(req, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut n).is_err() || body.len() > MAX {
                    status = 0;
                    break;
                }
                if n == 0 {
                    break;
                }
                body.extend_from_slice(&buf[..n as usize]);
            }
        }
        let _ = InternetCloseHandle(req);
        let _ = InternetCloseHandle(net);
        match status {
            200 => Ok(Some(body)),
            404 | 410 => Ok(None),
            s => Err(format!("HTTP {s}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &str = r#"{"Results":[{"ProductFamilyName":"Games","Products":[
        {"ProductId":"9NKCCHCFTHV2","Title":"VALORANT PC"},
        {"ProductId":"9N1NLJK9SKRN","Title":"VALORANT"}]}]}"#;

    #[test]
    fn store_match_is_exact_title_only() {
        assert_eq!(store_product_id(SEARCH.as_bytes(), "VALORANT").as_deref(), Some("9N1NLJK9SKRN"));
        assert_eq!(store_product_id(SEARCH.as_bytes(), "valorant").as_deref(), Some("9N1NLJK9SKRN"));
        assert_eq!(store_product_id(SEARCH.as_bytes(), "Deadlock"), None);
        assert_eq!(norm_title("Overcooked!™ All You Can Eat"), norm_title("overcooked all you can eat"));
    }

    #[test]
    fn poster_url_is_resized_https() {
        let json = r#"{"Products":[{"LocalizedProperties":[{"Images":[
            {"ImagePurpose":"BoxArt","Uri":"//store-images.s-microsoft.com/image/box"},
            {"ImagePurpose":"Poster","Uri":"//store-images.s-microsoft.com/image/poster"}]}]}]}"#;
        assert_eq!(store_poster_url(json.as_bytes()).as_deref(), Some("https://store-images.s-microsoft.com/image/poster?w=600&h=900&format=jpg&q=85"));
    }

    #[test]
    fn names_are_url_encoded() {
        assert_eq!(url_encode("League of Legends"), "League%20of%20Legends");
        assert_eq!(url_encode("R.E.P.O."), "R.E.P.O.");
        assert_eq!(url_encode("Overcooked! All"), "Overcooked%21%20All");
    }
}
