use std::path::{Path, PathBuf};
use std::process::Command;
use dialoguer::{Select, Input, Confirm};
use crate::config::{Config, save_config, display_config};

pub async fn run_tui(config: &mut Config) {
    loop {
        let _ = dialoguer::console::Term::stdout().clear_screen();
        
        println!("========================================");
        println!("       Lucida Music Downloader          ");
        println!("========================================");

        let options = &[
            "1. Download from URL (Album/Track)",
            "2. Search & Download Music",
            "3. Configure Download Location",
            "4. Cloudflare Bypass Settings",
            "5. UI & Performance Settings",
            "6. Exit"
        ];

        let selection = Select::new().clear(true)
            .with_prompt("Main Menu")
            .items(options)
            .default(0)
            .interact()
            .unwrap();

        match selection {
            0 => {
                // Download Album(s)
                let input_url: String = Input::new()
                    .with_prompt("Enter Album/Track URL(s) (or 'q' to go back)")
                    .interact_text()
                    .unwrap();

                let urls: Vec<String> = input_url
                    .split_whitespace()
                    .map(|s| s.trim_matches(|c| c == '"' || c == '\'' || c == '[' || c == ']').to_string())
                    .filter(|s| !s.is_empty())
                    .collect();

                if urls.is_empty() || urls[0] == "q" || urls[0] == "quit" || urls[0] == "back" {
                    continue;
                }

                // Run download
                run_tui_download(urls, config).await;
                println!("\nPress Enter to continue...");
                let _ = std::io::stdin().read_line(&mut String::new());
            }
            1 => {
                // Search & Download
                search_and_download_menu(config).await;
            }
            2 => {
                // Configure Download Location
                configure_location(config).await;
            }
            3 => {
                // Cloudflare Bypass Settings
                configure_cloudflare(config).await;
            }
            4 => {
                // UI & Performance Settings
                configure_ui_settings(config).await;
            }
            5 => {
                println!("Goodbye!");
                break;
            }
            _ => unreachable!()
        }
    }
}

async fn configure_location(config: &mut Config) {
    loop {
        let _ = dialoguer::console::Term::stdout().clear_screen();

        let current_path = config.download.default_output
            .as_ref()
            .map_or_else(|| "Not set (uses current directory)".to_string(), |p| p.display().to_string());
        
        let current_mount = config.download.mount_url
            .as_ref()
            .map_or_else(|| "Not set".to_string(), |m| m.clone());

        println!("\n--- Location Configuration ---");
        println!("Current Download Location: {}", current_path);
        println!("Network Share Mount URL:   {}", current_mount);
        println!("------------------------------");

        let options = &[
            "1. Set Local Directory",
            "2. Set Network Share Directory",
            "3. Custom (Use Finder folder picker)",
            "4. Go Back"
        ];

        let selection = Select::new().clear(true)
            .with_prompt("Select Output Type")
            .items(options)
            .default(0)
            .interact()
            .unwrap();

        match selection {
            0 => {
                // Local Directory
                let raw_path: String = Input::new()
                    .with_prompt("Paste Local Directory path")
                    .interact_text()
                    .unwrap();
                
                let path = normalize_path(&raw_path);
                config.download.default_output = Some(path.clone());
                config.download.mount_url = None; // Reset mount url
                
                let _ = save_config(config);
                println!("✓ Local download directory set to: {}", path.display());
            }
            1 => {
                // Network Share Directory
                let raw_path: String = Input::new()
                    .with_prompt("Paste Network Share Directory path")
                    .interact_text()
                    .unwrap();
                
                let path = normalize_path(&raw_path);
                config.download.default_output = Some(path.clone());
                
                println!("Normalizing and analyzing mount points...");
                if let Some(discovered_url) = discover_network_share(&path) {
                    println!("✓ Auto-discovered network share URL: {}", discovered_url);
                    let enable_auto = Confirm::new()
                        .with_prompt("Would you like to enable auto-mounting for this share?")
                        .default(true)
                        .interact()
                        .unwrap();
                    
                    if enable_auto {
                        config.download.mount_url = Some(discovered_url);
                    } else {
                        config.download.mount_url = None;
                    }
                } else {
                    println!("Could not auto-discover network share mount URL.");
                    let manual = Confirm::new()
                        .with_prompt("Would you like to enter the mount URL manually?")
                        .default(false)
                        .interact()
                        .unwrap();
                    
                    if manual {
                        let url: String = Input::new()
                            .with_prompt("Enter share URL (e.g. smb://10.10.27.10/Belmont)")
                            .interact_text()
                            .unwrap();
                        config.download.mount_url = Some(url);
                    } else {
                        config.download.mount_url = None;
                    }
                }

                let _ = save_config(config);
                println!("✓ Directory set to: {}", path.display());
            }
            2 => {
                // Finder folder picker
                if let Some(path) = choose_folder_via_finder() {
                    config.download.default_output = Some(path.clone());
                    
                    println!("Analyzing directory mount points...");
                    if let Some(discovered_url) = discover_network_share(&path) {
                        println!("✓ Detected network share: {}", discovered_url);
                        let enable_auto = Confirm::new()
                            .with_prompt("Enable auto-mounting for this share?")
                            .default(true)
                            .interact()
                            .unwrap();
                        
                        if enable_auto {
                            config.download.mount_url = Some(discovered_url);
                        } else {
                            config.download.mount_url = None;
                        }
                    } else {
                        config.download.mount_url = None;
                    }
                    
                    let _ = save_config(config);
                    println!("✓ Location selected: {}", path.display());
                } else {
                    println!("Folder selection cancelled.");
                }
            }
            3 => break,
            _ => unreachable!()
        }
    }
}

async fn configure_cloudflare(config: &mut Config) {
    loop {
        let _ = dialoguer::console::Term::stdout().clear_screen();

        println!("\n--- Cloudflare Cookie Settings ---");
        display_config(config);
        println!("----------------------------------");

        let options = &[
            "1. Auto-Fetch cookie (Bypass Cloudflare using browser)",
            "2. Manually enter cf_clearance cookie",
            "3. Clear saved cookies",
            "4. Go Back"
        ];

        let selection = Select::new().clear(true)
            .with_prompt("Select Action")
            .items(options)
            .default(0)
            .interact()
            .unwrap();

        match selection {
            0 => {
                println!("Starting browser automation to fetch cookie...");
                crate::invalidate_existing_cookies(config);
                match crate::cf_fetcher::fetch_cf_clearance_with_retry(false).await {
                    Ok(cookie) => {
                        if let Err(e) = crate::save_fetched_cookie(config, cookie) {
                            println!("Warning: Failed to save cookie: {}", e);
                        println!("\nPress Enter to continue...");
                        let _ = std::io::stdin().read_line(&mut String::new());
                        }
                    }
                    Err(e) => {
                        println!("Failed to fetch cf-clearance: {}", e);
                        println!("\nPress Enter to continue...");
                        let _ = std::io::stdin().read_line(&mut String::new());
                    }
                }
            }
            1 => {
                let cookie: String = Input::new()
                    .with_prompt("Paste cf_clearance cookie value")
                    .interact_text()
                    .unwrap();
                
                config.cloudflare.cf_clearance = Some(cookie);
                config.cloudflare.cf_clearance_valid = Some(true);
                config.cloudflare.cf_clearance_timestamp = Some(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs()
                );
                
                let _ = save_config(config);
                println!("✓ Manual cookie saved successfully.");
            }
            2 => {
                config.cloudflare.cf_clearance = None;
                config.cloudflare.cf_clearance_valid = Some(false);
                config.cloudflare.cf_clearance_timestamp = None;
                let _ = save_config(config);
                println!("✓ Cookies cleared.");
            }
            3 => break,
            _ => unreachable!()
        }
    }
}

async fn configure_ui_settings(config: &mut Config) {
    loop {
        let _ = dialoguer::console::Term::stdout().clear_screen();

        let track_workers = config.download.track_workers.unwrap_or(4);

        println!("\n--- UI & Performance Configuration ---");
        println!("Show Progress Bars: {}", config.ui.show_progress);
        println!("Colored Output:     {}", config.ui.colored_output);
        println!("Track Workers:      {}", track_workers);
        println!("--------------------------------------");

        let options = &[
            "1. Toggle Progress Bars",
            "2. Toggle Colored Output",
            "3. Change Concurrent Track Workers",
            "4. Go Back"
        ];

        let selection = Select::new().clear(true)
            .with_prompt("Select Setting to Change")
            .items(options)
            .default(0)
            .interact()
            .unwrap();

        match selection {
            0 => {
                config.ui.show_progress = !config.ui.show_progress;
                let _ = save_config(config);
                println!("✓ Progress bars set to: {}", config.ui.show_progress);
            }
            1 => {
                config.ui.colored_output = !config.ui.colored_output;
                let _ = save_config(config);
                println!("✓ Colored output set to: {}", config.ui.colored_output);
            }
            2 => {
                let workers: String = Input::new()
                    .with_prompt("Enter number of concurrent track workers (e.g. 1-8)")
                    .default(track_workers.to_string())
                    .interact_text()
                    .unwrap();
                
                if let Ok(w) = workers.parse::<usize>() {
                    config.download.track_workers = Some(w);
                    let _ = save_config(config);
                    println!("✓ Track workers set to: {}", w);
                } else {
                    println!("Invalid number entered.");
                }
            }
            3 => break,
            _ => unreachable!()
        }
    }
}

pub fn normalize_path(raw: &str) -> PathBuf {
    let mut cleaned = raw.trim().to_string();

    // Strip leading '[' and trailing ']' if present
    if cleaned.starts_with('[') && cleaned.ends_with(']') {
        cleaned = cleaned[1..cleaned.len() - 1].trim().to_string();
    }
    // Strip leading '"' and trailing '"' if present
    if cleaned.starts_with('"') && cleaned.ends_with('"') {
        cleaned = cleaned[1..cleaned.len() - 1].trim().to_string();
    }
    // Strip leading '\'' and trailing '\'' if present
    if cleaned.starts_with('\'') && cleaned.ends_with('\'') {
        cleaned = cleaned[1..cleaned.len() - 1].trim().to_string();
    }

    // Replace escaped spaces '\ ' with regular spaces ' '
    cleaned = cleaned.replace("\\ ", " ");

    PathBuf::from(cleaned)
}

pub fn discover_network_share(path: &Path) -> Option<String> {
    let components: Vec<_> = path.components().collect();
    if components.len() >= 3 && components[1].as_os_str() == "Volumes" {
        let volume_name = components[2].as_os_str().to_str()?;
        
        let output = Command::new("mount").output().ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let target_pattern = format!("on /Volumes/{}", volume_name);
        
        for line in stdout.lines() {
            if line.contains(&target_pattern) {
                // Example: //twan@10.10.27.10/Belmont on /Volumes/Belmont (smbfs, ...)
                if let Some(source) = line.split(" on ").next() {
                    let source = source.trim();
                    if source.starts_with("//") {
                        // Replace leading // with smb://
                        return Some(format!("smb:{}", source));
                    }
                }
            }
        }
    }
    None
}

pub fn choose_folder_via_finder() -> Option<PathBuf> {
    println!("Opening macOS Finder folder picker...");
    let script = "tell application \"System Events\" to activate\n\
                  POSIX path of (choose folder with prompt \"Select Lucida Download Directory\")";
    let output = Command::new("osascript")
        .arg("-e")
        .arg(script)
        .output();

    match output {
        Ok(output) => {
            if output.status.success() {
                let path_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !path_str.is_empty() {
                    Some(PathBuf::from(path_str))
                } else {
                    None
                }
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                if !stderr.contains("User canceled") {
                    eprintln!("Error running Finder folder picker: {}", stderr);
                }
                None
            }
        }
        Err(e) => {
            eprintln!("Failed to execute osascript: {}", e);
            None
        }
    }
}

async fn run_tui_download(urls: Vec<String>, config: &Config) {
    // Check auto-mount before download
    let output = config.download.default_output.clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap());
        
    if !output.exists() {
        if let Some(ref mount_url) = config.download.mount_url {
            if crate::try_mount_share(mount_url) {
                // Poll output directory for up to 5 seconds
                for _ in 0..10 {
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    if output.exists() {
                        println!("✓ Output directory is now accessible.");
                        break;
                    }
                }
            }
        }
    }

    if !output.exists() {
        println!("Error: Output directory {} is not accessible.", output.display());
        return;
    }

    println!("Starting download for {} albums...", urls.len());

    crate::ui::MULTI_PROGRESS.get_or_init(|| indicatif::MultiProgress::new());

    let (cf_clearance, user_agent) = if config.cloudflare.cf_clearance_valid.unwrap_or(false) {
        (config.cloudflare.cf_clearance.clone(), config.cloudflare.user_agent.clone())
    } else {
        (None, None)
    };

    let client = {
        let mut client = reqwest::ClientBuilder::new();
        if let Some(ref user_agent) = user_agent {
            client = client.user_agent(user_agent.clone());
        }
        
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7".parse().unwrap());
        headers.insert("Accept-Language", "en-US,en;q=0.9".parse().unwrap());
        headers.insert("Sec-Ch-Ua", "\"Chromium\";v=\"124\", \"Google Chrome\";v=\"124\", \"Not-A.Brand\";v=\"99\"".parse().unwrap());
        headers.insert("Sec-Ch-Ua-Mobile", "?0".parse().unwrap());
        headers.insert("Sec-Ch-Ua-Platform", "\"macOS\"".parse().unwrap());
        headers.insert("Sec-Fetch-Dest", "document".parse().unwrap());
        headers.insert("Sec-Fetch-Mode", "navigate".parse().unwrap());
        headers.insert("Sec-Fetch-Site", "none".parse().unwrap());
        headers.insert("Sec-Fetch-User", "?1".parse().unwrap());
        headers.insert("Upgrade-Insecure-Requests", "1".parse().unwrap());

        if let Some(ref cf_clearance) = cf_clearance {
            headers.insert(reqwest::header::COOKIE, format!("cf_clearance={cf_clearance}").try_into().unwrap());
        }
        
        client = client.default_headers(headers);
        client.build().unwrap()
    };

    let download_config = crate::models::DownloadConfig {
        country: "auto".to_string(),
        metadata: true,
        private: false,
        show_progress: config.ui.show_progress,
    };

    let skip_config = crate::models::SkipConfig {
        tracks: false,
        cover: false,
    };

    let urls_len = urls.len();
    let urls_arc = std::sync::Arc::new(std::sync::Mutex::new(urls));
    let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let worker_count = 1.min(urls_len);
    let track_workers_config = config.download.track_workers.unwrap_or(4);

    let _term_guard = crate::term_guard::TerminalGuard::new();
    let mut handles = Vec::new();
    for album_worker in 1..=worker_count {
        let client_clone = client.clone();
        let urls_clone = urls_arc.clone();
        let output_clone = output.clone();
        let dc_clone = download_config.clone();
        let running_clone = running.clone();
        let cf_clone = cf_clearance.clone();
        let ua_clone = user_agent.clone();

        handles.push(tokio::spawn(async move {
            crate::workers::run_album_worker(
                client_clone,
                urls_clone,
                output_clone,
                false,
                false,
                None,
                false,
                dc_clone,
                track_workers_config,
                skip_config,
                running_clone,
                album_worker,
                cf_clone,
                ua_clone,
            ).await;
        }));
    }

    for handle in handles {
        let _ = handle.await;
    }

    println!("Download workflow completed!");
}

async fn search_and_download_menu(config: &mut Config) {
    let query: String = Input::new()
        .with_prompt("Enter search query (or 'q' to go back)")
        .interact_text()
        .unwrap();

    let trimmed = query.trim();
    if trimmed.is_empty() || trimmed == "q" || trimmed == "quit" || trimmed == "back" {
        return;
    }

    let services = &["Qobuz (default)", "Tidal", "Amazon Music (broken)", "Deezer", "Spotify", "SoundCloud", "Go Back"];
    let service_selection = Select::new().clear(true)
        .with_prompt("Select Service to Search")
        .items(services)
        .default(0)
        .interact()
        .unwrap();

    if service_selection == services.len() - 1 {
        return;
    }

    let service_id = match service_selection {
        0 => "qobuz",
        1 => "tidal",
        2 => "amazon",
        3 => "deezer",
        4 => "spotify",
        5 => "soundcloud",
        _ => unreachable!(),
    };

    println!("Searching Lucida for \"{}\" on {}...", query, services[service_selection]);

    // Build the request client
    let (cf_clearance, user_agent) = if config.cloudflare.cf_clearance_valid.unwrap_or(false) {
        (config.cloudflare.cf_clearance.clone(), config.cloudflare.user_agent.clone())
    } else {
        (None, None)
    };

    let client = {
        let mut client = reqwest::ClientBuilder::new();
        if let Some(ref user_agent) = user_agent {
            client = client.user_agent(user_agent.clone());
        }
        
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7".parse().unwrap());
        headers.insert("Accept-Language", "en-US,en;q=0.9".parse().unwrap());
        headers.insert("Sec-Ch-Ua", "\"Chromium\";v=\"124\", \"Google Chrome\";v=\"124\", \"Not-A.Brand\";v=\"99\"".parse().unwrap());
        headers.insert("Sec-Ch-Ua-Mobile", "?0".parse().unwrap());
        headers.insert("Sec-Ch-Ua-Platform", "\"macOS\"".parse().unwrap());
        headers.insert("Sec-Fetch-Dest", "document".parse().unwrap());
        headers.insert("Sec-Fetch-Mode", "navigate".parse().unwrap());
        headers.insert("Sec-Fetch-Site", "none".parse().unwrap());
        headers.insert("Sec-Fetch-User", "?1".parse().unwrap());
        headers.insert("Upgrade-Insecure-Requests", "1".parse().unwrap());

        if let Some(ref cf_clearance) = cf_clearance {
            headers.insert(reqwest::header::COOKIE, format!("cf_clearance={cf_clearance}").try_into().unwrap());
        }
        
        client = client.default_headers(headers);
        client.build().unwrap()
    };

    let country = match service_id {
        "qobuz" => "GB",
        "deezer" => "FR",
        _ => "US",
    };

    match crate::requests::search_tracks(&client, &query, service_id, country, cf_clearance.as_deref(), user_agent.as_deref()).await {
        Ok(tracks) => {
            if tracks.is_empty() {
                println!("No results found.");
                println!("\nPress Enter to continue...");
                let _ = std::io::stdin().read_line(&mut String::new());
                return;
            }

            println!("\nFound {} results:", tracks.len());
            
            let max_artist_len = tracks.iter().map(|t| t.artist.chars().count()).max().unwrap_or(0).min(30);
            let max_title_len = tracks.iter().map(|t| t.name.chars().count()).max().unwrap_or(0).min(40);
            
            let truncate_pad = |s: &str, max: usize| -> String {
                let chars: Vec<char> = s.chars().collect();
                if chars.len() > max {
                    let mut truncated: String = chars.into_iter().take(max - 3).collect();
                    truncated.push_str("...");
                    truncated
                } else {
                    let mut padded = String::from(s);
                    padded.push_str(&" ".repeat(max - chars.len()));
                    padded
                }
            };

            let mut display_options: Vec<String> = tracks.iter()
                .map(|t| {
                    let artist_col = truncate_pad(&t.artist, max_artist_len);
                    let title_col = truncate_pad(&t.name, max_title_len);
                    
                    format!("{}   {}   {}", 
                        dialoguer::console::style(artist_col).cyan(), 
                        title_col, 
                        dialoguer::console::style(t.album.clone()).dim()
                    )
                })
                .collect();
            display_options.push("Cancel".to_string());

            let track_selection = Select::new().clear(true)
                .with_prompt("Select track to download")
                .items(&display_options)
                .default(0)
                .interact()
                .unwrap();

            if track_selection < tracks.len() {
                let selected_track = &tracks[track_selection];
                
                let mut download_url = selected_track.url.clone();
                let mut is_album = false;
                
                if let Some(album_url) = &selected_track.album_url {
                    let dl_album = dialoguer::Confirm::new()
                        .with_prompt(format!("Download the entire album '{}' instead?", selected_track.album))
                        .default(false)
                        .interact()
                        .unwrap();
                        
                    if dl_album {
                        download_url = album_url.clone();
                        is_album = true;
                    }
                }

                if is_album {
                    println!("Downloading album \"{}\" by {}...", selected_track.album, selected_track.artist);
                } else {
                    println!("Downloading track \"{}\" by {}...", selected_track.name, selected_track.artist);
                }
                run_tui_download(vec![download_url], config).await;
                println!("\nPress Enter to continue...");
                let _ = std::io::stdin().read_line(&mut String::new());
            }
        }
        Err(e) => {
            println!("Error performing search: {}", e);
            println!("Note: If you got a 403 Forbidden error, you may need to refresh your Cloudflare bypass cookie.");
            println!("\nPress Enter to continue...");
            let _ = std::io::stdin().read_line(&mut String::new());
        }
    }
}

