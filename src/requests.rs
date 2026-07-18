use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use reqwest::header::CONTENT_TYPE;
use reqwest::{Client, StatusCode, Url};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use tokio::time;

use crate::models::{
    Account, DownloadConfig, Token, Track, TrackDownload, TrackDownloadRequest,
    TrackDownloadResult, TrackDownloadStatus, Upload, WorkerIds,
};

pub async fn resolve_album(
    client: &Client,
    url: &str,
    country: &str,
    running: &Arc<AtomicBool>,
    album_worker: usize,
    cf_cookie: Option<&str>,
    user_agent: Option<&str>,
) -> Option<String> {
    loop {
        let mut builder = client.get(Url::parse_with_params("https://lucida.to/", &[("url", url), ("country", country)]).unwrap());
        if let Some(cf) = cf_cookie {
            builder = builder.header(reqwest::header::COOKIE, format!("cf_clearance={}", cf));
        }
        if let Some(ua) = user_agent {
            builder = builder.header(reqwest::header::USER_AGENT, ua);
        }
        let response = builder.send().await.unwrap();

        let status = response.status();

        if status == StatusCode::OK {
            break Some(response.text().await.unwrap());
        }

        crate::mprintln!(
            "[WORKER {album_worker}] received code {} when resolving album",
            status.as_u16()
        );

        if status == StatusCode::FORBIDDEN {
            crate::mprintln!("[WORKER {album_worker}] Cloudflare 403 error from lucida.to");
            crate::mprintln!("  Run 'lucida --fetch-cf <urls>' to automatically get a fresh clearance cookie");
        }

        if !running.load(Ordering::Relaxed) {
            return None;
        }

        time::sleep(Duration::from_secs(5)).await;
    }
}

pub async fn request_track_download(
    client: &Client,
    track: &Track,
    token_expiry: u64,
    config: &DownloadConfig,
    workers: WorkerIds,
    cf_cookie: Option<&str>,
    user_agent: Option<&str>,
) -> TrackDownload {
    loop {
        let mut builder = client.post("https://lucida.to/api/load?url=%2Fapi%2Ffetch%2Fstream%2Fv2");
        if let Some(cf) = cf_cookie {
            builder = builder.header(reqwest::header::COOKIE, format!("cf_clearance={}", cf));
        }
        if let Some(ua) = user_agent {
            builder = builder.header(reqwest::header::USER_AGENT, ua);
        }
        let response = builder.json(&TrackDownloadRequest {
                account: Account {
                    id: &config.country,
                    r#type: "country",
                },
                compat: false,
                downscale: "original",
                handoff: true,
                metadata: config.metadata,
                private: config.private,
                token: Token {
                    expiry: token_expiry,
                    primary: &track.csrf,
                    secondary: track.csrf_fallback.as_deref(),
                },
                upload: Upload { enabled: false },
                url: &track.url,
            })
            .send()
            .await
            .unwrap();

        let status = response.status();

        if status == StatusCode::OK {
            if let Ok(track_download) = response.json().await {
                match track_download {
                    TrackDownloadResult::Ok(track_download) => break track_download,
                    TrackDownloadResult::Error { error, .. } => {
                        crate::mprintln!("{workers} error when requesting track download: {error}");

                        time::sleep(Duration::from_secs(5)).await;
                    }
                }
            } else {
                crate::mprintln!("{workers} invalid JSON when requesting track download");

                time::sleep(Duration::from_secs(5)).await;
            }
        } else {
            crate::mprintln!(
                "{workers} received code {} when requesting track download",
                status.as_u16()
            );

            time::sleep(Duration::from_secs(5)).await;
        }
    }
}

pub async fn track_download_status(
    client: &Client,
    stream: &TrackDownload,
    workers: WorkerIds,
) -> Option<TrackDownloadStatus> {
    loop {
        let response = client
            .get(format!(
                "https://{}.lucida.to/api/fetch/request/{}",
                stream.server, stream.handoff
            ))
            .send()
            .await
            .unwrap();

        let status = response.status();

        if status == StatusCode::OK {
            break Some(response.json().await.unwrap());
        }

        crate::mprintln!(
            "{workers} received code {} when checking track processing status",
            status.as_u16()
        );

        if status == StatusCode::INTERNAL_SERVER_ERROR || status == StatusCode::NOT_FOUND {
            break None;
        }

        time::sleep(Duration::from_secs(5)).await;
    }
}

pub async fn download_track(
    client: &Client,
    stream: &TrackDownload,
    workers: WorkerIds,
) -> Option<(UnboundedReceiver<Result<Vec<u8>, ()>>, String, Option<u64>)> {
    loop {
        let mut response = client
            .get(format!(
                "https://{}.lucida.to/api/fetch/request/{}/download",
                stream.server, stream.handoff
            ))
            .send()
            .await
            .unwrap();

        let status = response.status();

        if status == StatusCode::OK {
            let mime_type = response.headers()[CONTENT_TYPE]
                .to_str()
                .unwrap()
                .to_owned();
                
            let content_length = response.content_length();

            let (tx, rx) = mpsc::unbounded_channel();

            tokio::spawn(async move {
                loop {
                    let result = response.chunk().await;

                    match result {
                        Ok(chunk) => match chunk {
                            Some(chunk) => tx.send(Ok(chunk.to_vec())).unwrap(),
                            None => break,
                        },
                        Err(err) => {
                            crate::mprintln!("{workers} error when downloading track audio: {err}");
                            tx.send(Err(())).unwrap();
                            break;
                        }
                    }
                }
            });

            break Some((rx, mime_type, content_length));
        }

        crate::mprintln!(
            "{workers} received code {} when downloading track audio",
            status.as_u16()
        );

        if status == StatusCode::INTERNAL_SERVER_ERROR || status == StatusCode::NOT_FOUND {
            break None;
        }

        time::sleep(Duration::from_secs(5)).await;
    }
}

pub async fn download_album_cover(
    client: &Client,
    url: &str,
    album_worker: usize,
) -> Option<UnboundedReceiver<Result<Vec<u8>, ()>>> {
    loop {
        let mut response = client.get(url).send().await.unwrap();
        let status = response.status();

        if status == StatusCode::OK {
            let (tx, rx) = mpsc::unbounded_channel();

            tokio::spawn(async move {
                loop {
                    let result = response.chunk().await;

                    match result {
                        Ok(chunk) => match chunk {
                            Some(chunk) => tx.send(Ok(chunk.to_vec())).unwrap(),
                            None => break,
                        },
                        Err(err) => {
                            crate::mprintln!(
                                "[WORKER {album_worker}] error when downloading album cover: {err}"
                            );

                            tx.send(Err(())).unwrap();
                            break;
                        }
                    }
                }
            });

            break Some(rx);
        } else if status == StatusCode::NOT_FOUND {
            crate::mprintln!("[WORKER {album_worker}] album doesn't have a cover");
            break None;
        }

        crate::mprintln!(
            "[WORKER {album_worker}] received code {} when downloading album cover from {url}",
            status.as_u16()
        );
    }
}

#[derive(Debug, Clone)]
pub struct SearchResultTrack {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub album: String,
    pub url: String,
    pub album_url: Option<String>,
}

fn get_results_object(val: &serde_json::Value) -> Option<&serde_json::Map<String, serde_json::Value>> {
    if let Some(arr) = val.as_array() {
        for item in arr {
            if let Some(res) = get_results_object(item) {
                return Some(res);
            }
        }
    } else if let Some(obj) = val.as_object() {
        if let Some(data) = obj.get("data").and_then(|d| d.as_object()) {
            if let Some(results) = data.get("results").and_then(|r| r.as_object()) {
                if let Some(rr) = results.get("results").and_then(|rr| rr.as_object()) {
                    return Some(rr);
                }
            }
        }
        for (_, value) in obj {
            if let Some(res) = get_results_object(value) {
                return Some(res);
            }
        }
    }
    None
}

fn extract_tracks_from_array(arr: &Vec<serde_json::Value>, formatted_tracks: &mut Vec<SearchResultTrack>) {
    for item in arr {
        if let Some(obj) = item.as_object() {
            if let (Some(id), Some(title), Some(url)) = (
                obj.get("id").and_then(|v| v.as_str()),
                obj.get("title").and_then(|v| v.as_str()),
                obj.get("url").and_then(|v| v.as_str()),
            ) {
                let mut track = SearchResultTrack {
                    id: id.to_string(),
                    name: title.to_string(),
                    artist: String::new(),
                    album: "Unknown Album".to_string(),
                    url: url.to_string(),
                    album_url: None,
                };
                
                if let Some(album) = obj.get("album").and_then(|a| a.as_object()) {
                    if let Some(t) = album.get("title").and_then(|t| t.as_str()) {
                        track.album = t.to_string();
                    }
                    if let Some(u) = album.get("url").and_then(|u| u.as_str()) {
                        track.album_url = Some(u.to_string());
                    }
                }
                
                if let Some(artists) = obj.get("artists").and_then(|a| a.as_array()) {
                    let mut artist_names = Vec::new();
                    for artist in artists {
                        if let Some(name) = artist.get("name").and_then(|n| n.as_str()) {
                            artist_names.push(name.to_string());
                        }
                    }
                    track.artist = artist_names.join(", ");
                }
                
                formatted_tracks.push(track);
            }
        }
    }
}

fn check_for_error(val: &serde_json::Value) -> Option<String> {
    if let Some(arr) = val.as_array() {
        for item in arr {
            if let Some(err) = check_for_error(item) {
                return Some(err);
            }
        }
    } else if let Some(obj) = val.as_object() {
        if let Some(data) = obj.get("data").and_then(|d| d.as_object()) {
            if let Some(results) = data.get("results").and_then(|r| r.as_object()) {
                if let Some(success) = results.get("success").and_then(|s| s.as_bool()) {
                    if !success {
                        if let Some(err_msg) = results.get("error").and_then(|e| e.as_str()) {
                            return Some(err_msg.to_string());
                        }
                    }
                }
            }
        }
        for (_, value) in obj {
            if let Some(err) = check_for_error(value) {
                return Some(err);
            }
        }
    }
    None
}

pub async fn search_tracks(
    client: &Client,
    query: &str,
    service: &str,
    country: &str,
    cf_clearance: Option<&str>,
    user_agent: Option<&str>,
) -> Result<Vec<SearchResultTrack>, anyhow::Error> {
    let url = reqwest::Url::parse_with_params(
        "https://lucida.to/search",
        &[("service", service), ("country", country), ("query", &query.replace("+", "%20"))],
    )?;

    let mut builder = client.get(url.clone());
    
    if let Some(cf) = cf_clearance {
        builder = builder.header(reqwest::header::COOKIE, format!("cf_clearance={}", cf));
    }
    if let Some(ua) = user_agent {
        builder = builder.header(reqwest::header::USER_AGENT, ua);
    }
    
    builder = builder
        .header(reqwest::header::ACCEPT, "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8")
        .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.5")
        .header(reqwest::header::ACCEPT_ENCODING, "gzip, deflate, br")
        .header(reqwest::header::CONNECTION, "keep-alive")
        .header(reqwest::header::UPGRADE_INSECURE_REQUESTS, "1")
        .header("Sec-Fetch-Dest", "document")
        .header("Sec-Fetch-Mode", "navigate")
        .header("Sec-Fetch-Site", "same-origin")
        .header("Sec-Fetch-User", "?1");

    let response = builder.send().await?;
    let status = response.status();
    
    if status != reqwest::StatusCode::OK {
        if status == reqwest::StatusCode::FORBIDDEN {
            return Err(anyhow::anyhow!("403 Forbidden from lucida.to. Please refresh Cloudflare cookies."));
        }
        return Err(anyhow::anyhow!("Received status code {} from lucida.to", status.as_u16()));
    }

    let html = response.text().await?;

    let start_marker = "const data = ";
    let end_marker = "];";
    
    let start_idx = match html.find(start_marker) {
        Some(idx) => idx + start_marker.len(),
        None => return Err(anyhow::anyhow!("Could not find '{}' in response. HTML snippet: {}", start_marker, html.chars().take(500).collect::<String>())),
    };
        
    let end_idx = match html[start_idx..].find(end_marker) {
        Some(idx) => idx + start_idx + 1,
        None => return Err(anyhow::anyhow!("Could not find '{}' in response", end_marker)),
    };

    let snippet = &html[start_idx..end_idx];
    
    let parsed_value: serde_json::Value = match json5::from_str(snippet) {
        Ok(v) => v,
        Err(e) => return Err(anyhow::anyhow!("Failed to parse JSON: {}", e)),
    };
    
    if let Some(err_msg) = check_for_error(&parsed_value) {
        return Err(anyhow::anyhow!("Lucida backend error: {}", err_msg));
    }

    let mut formatted_tracks = Vec::new();
    if let Some(results_obj) = get_results_object(&parsed_value) {
        if let Some(top_results) = results_obj.get("top_results").and_then(|v| v.as_array()) {
            extract_tracks_from_array(top_results, &mut formatted_tracks);
        }
        if let Some(tracks) = results_obj.get("tracks").and_then(|v| v.as_array()) {
            extract_tracks_from_array(tracks, &mut formatted_tracks);
        }
        if let Some(albums) = results_obj.get("albums").and_then(|v| v.as_array()) {
            extract_tracks_from_array(albums, &mut formatted_tracks);
        }
    }

    Ok(formatted_tracks)
}
