use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future;
use reqwest::Client;
use tokio::time;

use crate::models::{
    AlbumInfo, AlbumYear, DownloadConfig, PageData, Service, SkipConfig, Track, WorkerIds,
};
use crate::{requests, text_utils, workers};

#[expect(
    clippy::too_many_arguments,
    reason = "this function is called from a single place"
)]
pub async fn download_album(
    client: Client,
    url: &str,
    output_path: &Path,
    force_download: bool,
    group_singles: bool,
    album_year: Option<AlbumYear>,
    flatten_directories: bool,
    config: DownloadConfig,
    track_workers: usize,
    skip: SkipConfig,
    running: Arc<AtomicBool>,
    album_worker: usize,
    cf_cookie: Option<String>,
    user_agent: Option<String>,
) {
    let Some(page_data) = resolve_album(&client, url, &config, &running, album_worker, cf_cookie.as_deref(), user_agent.as_deref()).await else {
        return;
    };

    let album = AlbumInfo::new(page_data.info, page_data.token);

    crate::mprintln!(
        "[WORKER {album_worker}] downloading album {} - {} with {} tracks",
        album.artist_name, album.title, album.track_count
    );

    let is_grouped_single = group_singles
        && album.track_count == 1
        && album
            .tracks
            .iter()
            .all(|track| track.1.title == album.title);

    let album_path = {
        let sanitized_artist_name = text_utils::sanitize_file_name(&album.artist_name);

        let album_directory = if is_grouped_single {
            "Singles".into()
        } else {
            let sanitized_album_title = text_utils::sanitize_file_name(&album.title);

            match album_year {
                Some(AlbumYear::Append) => {
                    format!("{} ({})", sanitized_album_title, album.release_year)
                }
                Some(AlbumYear::Prepend) => {
                    format!("({}) {}", album.release_year, sanitized_album_title)
                }
                None => sanitized_album_title,
            }
        };

        let album_directory = if flatten_directories {
            vec![format!("{sanitized_artist_name} - {album_directory}")]
        } else {
            vec![sanitized_artist_name, album_directory]
        };

        let mut album_path = PathBuf::from(output_path);
        album_path.extend(album_directory);

        album_path
    };

    if let Err(e) = fs::create_dir_all(&album_path) {
        crate::mprintln!(
            "[WORKER {album_worker}] error: failed to create directory {}: {}",
            album_path.display(),
            e
        );
        return;
    }

    let tracks_len = album.tracks.len();
    let tracks = Arc::new(Mutex::new(album.tracks));
    let album_path = Arc::new(album_path);

    if !skip.tracks {
        let worker_count = track_workers.min(tracks_len);

        crate::mprintln!("[WORKER {album_worker}] spawning {worker_count} track workers");

        for result in future::join_all((1..=worker_count).map(|track_worker| {
            tokio::spawn(workers::run_track_worker(
                client.clone(),
                page_data.original_service,
                tracks.clone(),
                album.track_count,
                is_grouped_single,
                page_data.token_expiry,
                force_download,
                config.clone(),
                album_path.clone(),
                WorkerIds {
                    track: track_worker,
                    album: album_worker,
                },
                cf_cookie.clone(),
                user_agent.clone(),
            ))
        }))
        .await
        {
            result.unwrap();
        }
    }

    if !skip.cover && !is_grouped_single {
        download_album_cover(
            client,
            &album.title,
            page_data.original_service,
            &album.cover_artwork_url,
            force_download,
            &album_path,
            album_worker,
        )
        .await;
    }
}

async fn resolve_album(
    client: &Client,
    url: &str,
    config: &DownloadConfig,
    running: &Arc<AtomicBool>,
    album_worker: usize,
    cf_cookie: Option<&str>,
    user_agent: Option<&str>,
) -> Option<PageData> {
    crate::mprintln!("[WORKER {album_worker}] resolving album {url}");

    let html = loop {
        let html =
            requests::resolve_album(client, url, &config.country, running, album_worker, cf_cookie, user_agent).await?;

        if let Some(error) = [
            "An error occured trying to process your request.",
            "Message: \"Cannot contact any valid server\"",
            "An error occurred. Had an issue getting that item, try again.",
        ]
        .into_iter()
        .find(|&error| html.contains(error))
        {
            crate::mprintln!("[WORKER {album_worker}] HTML contains error: {error}");

            if !running.load(Ordering::Relaxed) {
                return None;
            }

            time::sleep(Duration::from_secs(5)).await;
        } else {
            break html;
        }
    };

    let json_str = text_utils::parse_enclosed_value(
            ",{\"type\":\"data\",\"data\":",
            ",\"uses\":{\"url\":1}}];\n",
            &html,
        );

    match json5::from_str(json_str) {
        Ok(page_data) => Some(page_data),
        Err(e) => {
            if e.to_string().contains("amazon") {
                crate::mprintln!("[WORKER {album_worker}] Amazon Music is not supported by lucida.to");
                crate::mprintln!("[WORKER {album_worker}] Please use Qobuz (play.qobuz.com) or Tidal (tidal.com) URLs");
                crate::mprintln!("[WORKER {album_worker}] Amazon Music URLs are not compatible with this service");
            } else {
                crate::mprintln!("[WORKER {album_worker}] Error parsing lucida.to response: {}", e);
            }
            None
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "this function is called from a single place"
)]
pub async fn download_track(
    client: Client,
    service: Service,
    track: &Track,
    track_number: Option<u32>,
    track_count: u32,
    is_grouped_single: bool,
    token_expiry: u64,
    force_download: bool,
    config: &DownloadConfig,
    album_path: Arc<PathBuf>,
    workers: WorkerIds,
    cf_cookie: Option<&str>,
    user_agent: Option<&str>,
) {
    // HACK(jel): this seems to be the only way to detect tracks that are impossible
    // to download yet
    if matches!(service, Service::Qobuz) && track.producers.is_none() {
        crate::mprintln!("{workers} skipping unavailable track {}", track.title);
        return;
    }

    let file_stem =
        text_utils::format_track_stem(track, track_number, track_count, is_grouped_single);

    if !force_download
        && fs::read_dir(album_path.as_path()).unwrap().any(|entry| {
            let entry = entry.unwrap();

            entry.file_type().unwrap().is_file()
                && entry
                    .path()
                    .file_stem()
                    .is_some_and(|stem| stem.to_str().unwrap() == file_stem)
        })
    {
        crate::mprintln!("{workers} track {} is already downloaded", track.title);
        return;
    }

    crate::mprintln!("{workers} downloading track {}", track.title);

    'request_track_download: loop {
        let track_download =
            requests::request_track_download(&client, track, token_expiry, config, workers, cf_cookie, user_agent).await;

        let mut last_status: Option<(String, String, Instant)> = None;

        loop {
            let Some(track_download) =
                requests::track_download_status(&client, &track_download, workers).await
            else {
                continue 'request_track_download;
            };

            if last_status.as_ref().is_none_or(|last_status| {
                (&track_download.status, &track_download.message)
                    != (&last_status.0, &last_status.1)
            }) {
                crate::mprintln!(
                    "{workers} new download status: {}: {}",
                    track_download.status,
                    track_download.message.replace("{item}", &track.title)
                );

                last_status = Some((
                    track_download.status.clone(),
                    track_download.message,
                    Instant::now(),
                ));
            } else if let Some(last_status) = last_status.as_ref()
                && last_status.2.elapsed() >= Duration::from_secs(30)
            {
                crate::mprintln!(
                    "{workers} download status stuck for 30 seconds on {}: {}, retrying",
                    last_status.0,
                    last_status.1.replace("{item}", &track.title)
                );

                continue 'request_track_download;
            }

            if track_download.status == "completed" {
                break;
            }

            time::sleep(Duration::from_secs(1)).await;
        }

        'download_track: loop {
            let Some((mut rx, mime_type, content_length)) =
                requests::download_track(&client, &track_download, workers).await
            else {
                continue 'request_track_download;
            };

            let file_extension = match mime_type.as_str() {
                "audio/flac" => "flac",
                _ => panic!("unsupported mime type {mime_type}"),
            };

            let file_name = format!("{file_stem}.{file_extension}");
            let part_path = album_path.join(format!("{file_name}.part"));
            let mut file = BufWriter::new(File::create(&part_path).unwrap());

            let mut pb = None;
            if config.show_progress {
                use indicatif::{ProgressBar, ProgressStyle};
                
                let style = ProgressStyle::default_bar()
                    .template("{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {bytes}/{total_bytes} ({eta}) {msg}")
                    .unwrap()
                    .progress_chars("#>-");

                let bar = if let Some(size) = content_length {
                    ProgressBar::new(size)
                } else {
                    ProgressBar::new_spinner()
                };

                bar.set_style(style);
                bar.set_message(track.title.clone());

                if let Some(mp) = crate::ui::MULTI_PROGRESS.get() {
                    pb = Some(mp.add(bar));
                } else {
                    pb = Some(bar);
                }
            }

            while let Some(result) = rx.recv().await {
                match result {
                    Ok(chunk) => {
                        file.write_all(&chunk).unwrap();
                        if let Some(pb) = &pb {
                            pb.inc(chunk.len() as u64);
                        }
                    }
                    Err(()) => {
                        if let Some(pb) = &pb {
                            pb.finish_and_clear();
                            if let Some(mp) = crate::ui::MULTI_PROGRESS.get() {
                                mp.remove(pb);
                            }
                        }
                        continue 'download_track;
                    }
                }
            }

            if let Some(pb) = &pb {
                pb.finish_with_message(format!("✓ {}", track.title));
            }

            fs::rename(part_path, album_path.join(file_name)).unwrap();
            break;
        }

        break;
    }
}

pub async fn download_album_cover(
    client: Client,
    title: &str,
    service: Service,
    url: &str,
    force_download: bool,
    album_path: &Path,
    album_worker: usize,
) {
    let cover_path = album_path.join("cover.jpg");

    if !force_download && cover_path.exists() {
        crate::mprintln!("[WORKER {album_worker}] {title} album cover is already downloaded");
        return;
    }

    crate::mprintln!("[WORKER {album_worker}] downloading {title} album cover");

    let url = match service {
        Service::Qobuz => {
            let stripped_url = url.strip_suffix(".jpg").unwrap();
            let end_index = stripped_url.rfind('_').unwrap() + 1;
            Cow::Owned(format!("{}org.jpg", &url[..end_index]))
        }
        Service::Tidal => Cow::Borrowed(url),
        Service::Amazon => {
            crate::mprintln!("[WORKER {album_worker}] Amazon Music is not supported for cover downloads");
            return;
        }
    };

    let part_path = album_path.join("cover.jpg.part");

    'download_album_cover: loop {
        let Some(mut rx) = requests::download_album_cover(&client, &url, album_worker).await else {
            return;
        };

        let mut file = BufWriter::new(File::create(&part_path).unwrap());

        while let Some(chunk) = rx.recv().await {
            match chunk {
                Ok(chunk) => file.write_all(&chunk).unwrap(),
                Err(()) => continue 'download_album_cover,
            }
        }

        file.flush().unwrap();
        break;
    }

    fs::rename(part_path, cover_path).unwrap();
}
