use std::process::Command;
use std::time::Duration;
use anyhow::{Result, anyhow, bail};

pub async fn fetch_cf_clearance(headless: bool) -> Result<(String, String)> {
    let script_path = std::path::PathBuf::from(std::env::current_dir().unwrap_or_default().join("scripts/fetch-cf-real-browser.js"));
    
    // Fallback if not running from repo root
    let final_path = if script_path.exists() {
        script_path
    } else {
        std::path::PathBuf::from("/Users/twan/Projects/lucida-downloader/scripts/fetch-cf-real-browser.js")
    };

    let headless_arg = if headless { "headless" } else { "headful" };
    
    let output = Command::new("node")
        .arg(&final_path)
        .arg("https://lucida.to/")
        .arg(headless_arg)
        .output()
        .map_err(|e| anyhow!("Failed to execute Node.js script: {}", e))?;
    
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if output.status.code() == Some(2) {
            // User aborted
            bail!("USER_ABORT");
        }
        return Err(anyhow!("Node.js script failed: {}", stderr));
    }
    
    let stdout = String::from_utf8_lossy(&output.stdout);
    
    let mut cookie = String::new();
    let mut user_agent = String::new();
    
    for line in stdout.lines() {
        if line.starts_with("COOKIE=") {
            cookie = line.trim_start_matches("COOKIE=").to_string();
        } else if line.starts_with("USER_AGENT=") {
            user_agent = line.trim_start_matches("USER_AGENT=").to_string();
        }
    }
    
    if cookie.is_empty() {
        return Err(anyhow!("No cf_clearance cookie returned"));
    }
    
    Ok((cookie, user_agent))
}

pub async fn fetch_cf_clearance_with_retry(headless: bool) -> Result<(String, String)> {
    let mut delay = Duration::from_secs(5);
    let mut attempt = 1;
    let max_attempts = 5; // Don't loop forever!
    
    loop {
        println!("Attempt {} to fetch cf-clearance from lucida.to...", attempt);
        
        match fetch_cf_clearance(headless).await {
            Ok((cookie, ua)) => {
                println!("✓ Successfully fetched cf-clearance from lucida.to on attempt {}", attempt);
                return Ok((cookie, ua));
            }
            Err(e) => {
                if e.to_string() == "USER_ABORT" {
                    eprintln!("✗ Browser closed by user. Aborting automatic fetch.");
                    return Err(anyhow!("Aborted by user."));
                }
                
                if attempt >= max_attempts {
                    return Err(anyhow!("Failed to fetch cf-clearance after {} attempts. Last error: {}", max_attempts, e));
                }
                
                eprintln!("✗ Failed to fetch from lucida.to (attempt {}): {}", attempt, e);
                eprintln!("  Retrying in {} seconds (Ctrl+C to cancel)...", delay.as_secs());
                
                tokio::time::sleep(delay).await;
                delay = std::cmp::min(delay * 2, Duration::from_secs(30));
                attempt += 1;
            }
        }
    }
}
