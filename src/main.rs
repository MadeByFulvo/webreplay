use std::{
    env, fs, thread,
    hash::{DefaultHasher, Hash, Hasher},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, atomic::{AtomicU64, Ordering}},
    time::{Duration, Instant, SystemTime},
};
use tiny_http::*;

type AppResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const ADDRESS: &str = "http://127.0.0.1:8080";
static NEXT_JOB: AtomicU64 = AtomicU64::new(0);

struct Gate {
    blocked: Option<Instant>,
    next: Option<Instant>,
}

static ARQUIVO: Mutex<Gate> = Mutex::new(Gate { blocked: None, next: None });
static WAYBACK: Mutex<Gate> = Mutex::new(Gate { blocked: None, next: None });

fn reply(req: Request, body: impl Into<Vec<u8>>, mime: &str, code: u16) {
    let _ = req.respond(Response::from_data(body)
        .with_header(Header::from_bytes("Content-Type", mime).unwrap())
        .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap())
        .with_header(Header::from_bytes("X-Content-Type-Options", "nosniff").unwrap())
        .with_status_code(code));
}

fn text(req: Request, body: impl Into<Vec<u8>>, code: u16) {
    reply(req, body, "text/plain; charset=utf-8", code);
}

fn valid_url(url: &str) -> bool {
    url.len() <= 4096
        && url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))
            .is_some_and(|s| !s.is_empty())
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn key<T: Hash>(value: T) -> String {
    let mut hash = DefaultHasher::new();
    value.hash(&mut hash);
    format!("{:016x}", hash.finish())
}

fn job_path(cache: &Path) -> PathBuf {
    cache.join(format!(".job-{}-{}", std::process::id(), NEXT_JOB.fetch_add(1, Ordering::Relaxed)))
}

fn cached(path: &Path) -> Option<Vec<u8>> {
    let age = fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()?;
    if age < Duration::from_secs(86400) { fs::read(path).ok() } else { None }
}

fn save_cache(cache: &Path, path: &Path, body: &[u8]) {
    let temp = job_path(cache);
    if fs::write(&temp, body).is_ok() { let _ = fs::rename(&temp, path); }
    let _ = fs::remove_file(temp);
}

fn wait_gate(gate: &Gate) -> bool {
    let now = Instant::now();
    if gate.blocked.is_some_and(|until| until > now) { return false; }
    if let Some(next) = gate.next { thread::sleep(next.saturating_duration_since(now)); }
    true
}

fn block_gate(gate: &mut Gate, retry: &str) {
    let delay = retry.trim().parse::<u64>().ok().map(Duration::from_secs)
        .or_else(|| httpdate::parse_http_date(retry.trim()).ok()
            .and_then(|date| date.duration_since(SystemTime::now()).ok()))
        .unwrap_or_default().max(Duration::from_secs(120));
    gate.blocked = Instant::now().checked_add(delay)
        .or_else(|| Instant::now().checked_add(Duration::from_secs(86400)));
}

fn curl(args: &[&str], timeout: &str, wayback: bool) -> AppResult<(Vec<u8>, u16)> {
    let mut gate = if wayback { WAYBACK.lock().map_err(|_| "Archive lock poisoned")? } else { ARQUIVO.lock().map_err(|_| "Archive lock poisoned")? };
    if !wait_gate(&gate) { return Ok((Vec::new(), 429)); }

    let result = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" })
        .args(["-sSLG", "--compressed", "--connect-timeout", "5",
            "--max-time", timeout, "--proto", "=https", "--proto-redir", "=https",
            "--max-redirs", "3", "--max-filesize", "15000000",
            "-w", "\n%{http_code}\n%header{retry-after}"])
        .args(args).output();
    gate.next = Some(Instant::now() + Duration::from_secs(2));
    let result = result?;
    if !result.status.success() {
        return Err(format!("Archive connection failed: {}", String::from_utf8_lossy(&result.stderr).trim()).into());
    }
    let mut body = result.stdout;
    let end = body.iter().rposition(|&b| b == b'\n').ok_or("Invalid HTTP response")?;
    let split = end.checked_sub(4).ok_or("Invalid HTTP response")?;
    if body[split] != b'\n' { return Err("Invalid HTTP response".into()); }
    let code: u16 = std::str::from_utf8(&body[split + 1..end])?.parse()?;
    if code == 429 { block_gate(&mut gate, &String::from_utf8_lossy(&body[end + 1..])); }
    body.truncate(split);
    Ok((body, code))
}

fn archive_error(req: Request, status: u16) {
    let code = match status { 429 | 404 | 403 => status, _ => 502 };
    text(req, format!("Archive returned HTTP {status}."), code);
}

fn search(req: Request, url: &str, cursor: &str, cache: &Path, wayback: bool) {
    let (index, mime) = if wayback {
        (cache.join(format!("wayback-{}.json", key((url, cursor)))), "application/json")
    } else {
        (cache.join(format!("index-{}.ndjson", key((url, cursor)))), "application/x-ndjson")
    };
    if let Some(body) = cached(&index) { return reply(req, body, mime, 200); }

    let query = format!("url={url}");
    let from = format!("from={cursor}");
    let mut args = if wayback {
        vec!["https://web.archive.org/cdx/search/cdx", "--data-urlencode", &query,
            "-d", "output=json", "-d", "matchType=exact", "-d", "collapse=timestamp:6",
            "-d", "filter=statuscode:200", "-d", "filter=mimetype:text/html", "-d", "fl=timestamp,original"]
    } else {
        vec!["https://arquivo.pt/wayback/cdx", "--data-urlencode", &query,
            "-d", "output=json", "-d", "matchType=exact", "-d", "collapseTime=6",
            "-d", "filter==status:200", "-d", "filter=mime:html", "-d", "fields=timestamp,url"]
    };
    if cursor == "first" { args.extend(["-d", "limit=12"]); }
    else if !cursor.is_empty() { args.extend(["-d", &from]); }

    match curl(&args, "35", wayback) {
        Ok((body, 200)) => {
            let data = String::from_utf8_lossy(&body);
            let valid = if wayback {
                data.trim_start().starts_with('[') && data.trim_end().ends_with(']')
            } else {
                data.lines().filter(|l| !l.trim().is_empty())
                    .all(|l| l.trim_start().starts_with('{') && l.trim_end().ends_with('}'))
            };
            if !valid { return text(req, "Invalid archive index response.", 502); }
            save_cache(cache, &index, &body);
            reply(req, body, mime, 200);
        }
        Ok((_, status)) => archive_error(req, status),
        Err(err) => text(req, err.to_string(), 502),
    }
}

fn snapshot(body: &str) -> Option<(&str, &str)> {
    let (date, original) = body.split_once('\n')?;
    (date.len() == 14 && date.bytes().all(|b| b.is_ascii_digit()) && valid_url(original))
        .then_some((date, original))
}

fn lookup(req: Request, cache: &Path, body: &str) {
    let Some((date, original)) = snapshot(body) else { return text(req, "Invalid snapshot", 400); };
    let month = &date[..6];
    let index = cache.join(format!("lookup-{}.json", key((month, original))));
    if let Some(body) = cached(&index) { return reply(req, body, "application/json", 200); }
    let query = format!("url={original}");
    let timestamp = format!("timestamp={month}15");
    match curl(&["https://archive.org/wayback/available", "--data-urlencode", &query,
        "-d", &timestamp], "20", true) {
        Ok((body, 200)) => {
            let data = String::from_utf8_lossy(&body);
            if !data.trim_start().starts_with('{') || !data.trim_end().ends_with('}') {
                return text(req, "Invalid availability response", 502);
            }
            save_cache(cache, &index, &body);
            reply(req, body, "application/json", 200);
        }
        Ok((_, status)) => archive_error(req, status),
        Err(err) => text(req, err.to_string(), 502),
    }
}

fn usable_image(img: &image::RgbImage) -> bool {
    if img.width() == 0 || img.height() == 0 { return false; }
    let first = img.get_pixel(0, 0).0;
    img.pixels().step_by(97)
        .filter(|pixel| pixel.0.iter().zip(first).any(|(&a, b)| a.abs_diff(b) > 12))
        .take(3).count() >= 3
}

fn screenshot(req: Request, cache: &Path, body: &str) {
    let Some((date, original)) = snapshot(body) else { return text(req, "Invalid snapshot", 400); };
    let name = format!("{}.png", key((date, original)));
    let output = cache.join(&name);
    if output.is_file() { return text(req, format!("/images/{name}"), 200); }
    let url = format!("url=https://arquivo.pt/noFrame/replay/{date}/{original}");
    let bytes = match curl(&["https://arquivo.pt/screenshot", "--data-urlencode", &url], "25", false) {
        Ok((bytes, 200)) => bytes,
        Ok((_, status)) => return archive_error(req, status),
        Err(err) => return text(req, err.to_string(), 502),
    };
    let img = match image::load_from_memory(&bytes) {
        Ok(img) => img.into_rgb8(),
        Err(_) => return text(req, "Invalid screenshot", 422),
    };
    if !usable_image(&img) { return text(req, "Blank screenshot", 422); }
    let temp = job_path(cache).with_extension("png");
    let result = img.save(&temp).map_err(|e| e.to_string())
        .and_then(|_| fs::rename(&temp, &output).map_err(|e| e.to_string()));
    let _ = fs::remove_file(temp);
    if result.is_err() && !output.is_file() { return text(req, "Could not cache screenshot", 500); }
    text(req, format!("/images/{name}"), 200);
}

fn find_browser() -> Option<PathBuf> {
    if let Some(path) = env::var_os("WEBREPLAY_BROWSER").map(PathBuf::from) {
        if path.is_file() { return Some(path); }
    }
    for root in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        let Some(root) = env::var_os(root).map(PathBuf::from) else { continue };
        for name in [r"Microsoft\Edge\Application\msedge.exe", r"Google\Chrome\Application\chrome.exe"] {
            let path = root.join(name);
            if path.is_file() { return Some(path); }
        }
    }
    for path in ["/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"] {
        if Path::new(path).is_file() { return Some(path.into()); }
    }
    for dir in env::split_paths(&env::var_os("PATH")?) {
        for name in ["msedge.exe", "chrome.exe", "microsoft-edge", "google-chrome", "chromium", "chromium-browser"] {
            let path = dir.join(name);
            if path.is_file() { return Some(path); }
        }
    }
    None
}

fn render(browser: &Path, work: &Path, url: &str) -> AppResult<()> {
    let png = work.join("frame.png");
    let dom = work.join("page.html");
    let mut child = Command::new(browser)
        .args(["--headless", "--no-first-run", "--no-default-browser-check", "--disable-extensions",
            "--hide-scrollbars", "--window-size=1280,720", "--force-device-scale-factor=1",
            "--timeout=15000", "--dump-dom"])
        .arg(format!("--user-data-dir={}", work.join("profile").display()))
        .arg(format!("--screenshot={}", png.display())).arg(url)
        .stdin(Stdio::null()).stdout(fs::File::create(&dom)?).stderr(Stdio::null()).spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() { return Err("Browser failed".into()); }
            break;
        }
        if start.elapsed() >= Duration::from_secs(30) {
            let _ = child.kill(); let _ = child.wait();
            return Err("Browser timed out".into());
        }
        thread::sleep(Duration::from_millis(100));
    }
    let page = String::from_utf8_lossy(&fs::read(dom)?).to_ascii_lowercase();
    let title = page.split_once("<title>").and_then(|(_, s)| s.split_once("</title>"))
        .map(|(s, _)| s.trim()).unwrap_or("");
    if title.contains("429") || title.contains("too many requests") {
        return Err("rate limited".into());
    }
    if page.trim().is_empty() || page.contains("chrome-error://chromewebdata")
        || page.contains("id=\"main-frame-error\"") || page.contains("wayback machine has not archived that url")
        || ["403 forbidden", "404 not found", "502 bad gateway", "503 service unavailable", "504 gateway timeout", "wayback machine error"].iter().any(|s| title.contains(*s)) {
        return Err("Archive page failed to load".into());
    }
    if !usable_image(&image::open(png)?.into_rgb8()) { return Err("Blank screenshot".into()); }
    Ok(())
}

fn wayback_capture(req: Request, cache: &Path, body: &str) {
    let Some((date, original)) = snapshot(body) else { return text(req, "Invalid snapshot", 400); };
    let name = format!("{}.png", key(("wayback", date, original)));
    let output = cache.join(&name);
    if output.is_file() { return text(req, format!("/images/{name}"), 200); }
    let Some(browser) = find_browser() else { return text(req, "Wayback fallback needs Edge or Chrome.", 501); };
    let mut gate = WAYBACK.lock().unwrap();
    if !wait_gate(&gate) { return archive_error(req, 429); }
    let work = job_path(cache);
    let url = format!("https://web.archive.org/web/{date}if_/{original}");
    let result: AppResult<()> = (|| {
        fs::create_dir(&work)?;
        render(&browser, &work, &url)?;
        if let Err(err) = fs::rename(work.join("frame.png"), &output) {
            if !output.is_file() { return Err(err.into()); }
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&work);
    gate.next = Some(Instant::now() + Duration::from_secs(2));
    match result {
        Ok(()) => text(req, format!("/images/{name}"), 200),
        Err(err) if err.to_string() == "rate limited" => {
            block_gate(&mut gate, ""); archive_error(req, 429);
        }
        Err(err) => text(req, err.to_string(), 422),
    }
}

fn handle(mut req: Request, cache: &Path) {
    let route = req.url().to_owned();
    if !req.headers().iter().any(|h| h.field.equiv("Host")
        && matches!(h.value.as_str(), "127.0.0.1:8080" | "localhost:8080")) {
        return text(req, "Invalid host", 403);
    }
    if req.method() == &Method::Get {
        if route == "/" { return reply(req, include_str!("index.html"), "text/html; charset=utf-8", 200); }
        if let Some(name) = route.strip_prefix("/images/") {
            if name.len() == 20 && name.ends_with(".png")
                && name.as_bytes()[..16].iter().all(u8::is_ascii_hexdigit) {
                if let Ok(file) = fs::File::open(cache.join(name)) {
                    let _ = req.respond(Response::from_file(file)
                        .with_header(Header::from_bytes("Content-Type", "image/png").unwrap())
                        .with_header(Header::from_bytes("Cache-Control", "private, max-age=86400").unwrap())
                        .with_header(Header::from_bytes("X-Content-Type-Options", "nosniff").unwrap()));
                    return;
                }
            }
        }
    }
    if req.method() != &Method::Post || !matches!(route.as_str(), "/api" | "/capture" | "/wayback-api" | "/lookup" | "/wayback-capture") {
        return text(req, "Not found", 404);
    }
    if !req.headers().iter().any(|h| h.field.equiv("X-WebReplay") && h.value.as_str() == "1") {
        return text(req, "Forbidden", 403);
    }
    let mut body = String::new();
    if req.as_reader().take(8193).read_to_string(&mut body).is_err() || body.len() > 8192 {
        return text(req, "Invalid request", 400);
    }
    match route.as_str() {
        "/capture" => return screenshot(req, cache, &body),
        "/lookup" => return lookup(req, cache, &body),
        "/wayback-capture" => return wayback_capture(req, cache, &body),
        _ => {}
    }
    let (url, cursor) = body.split_once('\n').unwrap_or((&body, ""));
    let valid_cursor = cursor.is_empty() || cursor == "first"
        || (cursor.len() == 6 && cursor.bytes().all(|b| b.is_ascii_digit()));
    if !valid_url(url) || !valid_cursor { return text(req, "Invalid URL or date", 400); }
    search(req, url, cursor, cache, route == "/wayback-api");
}

fn main() -> AppResult<()> {
    let cache = env::current_dir()?.join("cache/arquivo");
    fs::create_dir_all(&cache)?;
    let server = Server::http("127.0.0.1:8080")?;
    println!("WebReplay running at {ADDRESS}");
    let _ = if cfg!(windows) {
        Command::new("cmd").args(["/C", "start", "", ADDRESS]).spawn()
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg(ADDRESS).spawn()
    } else {
        Command::new("xdg-open").arg(ADDRESS).spawn()
    };
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for req in server.incoming_requests() { handle(req, &cache); }
            });
        }
    });
    Ok(())
}
