use std::{
    env, fs, thread,
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Cursor, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{LazyLock, Mutex, atomic::{AtomicU64, Ordering}},
    time::{Duration, Instant, SystemTime},
};
use serde_json::Value;
use tiny_http::{Header, Method, Request, Response, Server};

const HOST: &str = "127.0.0.1:8080";
const ADDRESS: &str = "http://127.0.0.1:8080";
const TEXT: &str = "text/plain; charset=utf-8";
const JSON: &str = "application/json";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const TTL: Duration = Duration::from_secs(86400);

static NEXT_JOB: AtomicU64 = AtomicU64::new(0);
static GALLERY_ID: AtomicU64 = AtomicU64::new(0);
static SNAPSHOTS: LazyLock<Mutex<HashMap<String, Vec<u8>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

type ApiResult<T> = Result<T, ApiError>;

struct ApiError {
    status: u16,
    message: String,
    retry: Duration,
}

impl ApiError {
    fn new(status: u16, message: impl ToString) -> Self {
        Self { status, message: message.to_string(), retry: Duration::ZERO }
    }

    fn upstream(message: impl ToString) -> Self { Self::new(502, message) }
    fn internal(message: impl ToString) -> Self { Self::new(500, message) }
    fn capture(message: impl ToString) -> Self { Self::new(422, message) }

    fn limited(header: &str) -> Self {
        let retry = header.trim().parse::<u64>().ok().map(Duration::from_secs)
            .or_else(|| httpdate::parse_http_date(header.trim()).ok()?
                .duration_since(SystemTime::now()).ok())
            .unwrap_or_default();
        Self { retry, ..Self::new(429, "Archive rate limited. Try again later.") }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Archive { Arquivo, Wayback }

struct Gate {
    next: Option<Instant>,
    blocked: Option<Instant>,
}

static ARQUIVO: Mutex<Gate> = Mutex::new(Gate { next: None, blocked: None });
static WAYBACK: Mutex<Gate> = Mutex::new(Gate { next: None, blocked: None });

impl Archive {
    fn request<T>(self, action: impl FnOnce() -> ApiResult<T>) -> ApiResult<T> {
        let lock = match self {
            Self::Arquivo => &ARQUIVO,
            Self::Wayback => &WAYBACK,
        };
        let mut gate = lock.lock().map_err(ApiError::internal)?;
        let now = Instant::now();

        if gate.blocked.is_some_and(|until| until > now) {
            return Err(ApiError::limited(""));
        }
        if let Some(next) = gate.next {
            thread::sleep(next.saturating_duration_since(now));
        }

        let result = action();
        gate.next = Some(Instant::now() + Duration::from_secs(2));

        if let Err(error) = &result {
            if error.status == 429 {
                gate.blocked = Instant::now()
                    .checked_add(error.retry.max(Duration::from_secs(120)))
                    .or_else(|| Instant::now().checked_add(TTL));
            }
        }
        result
    }
}

fn curl(args: &[&str], timeout: &str) -> ApiResult<Vec<u8>> {
    let output = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" })
        .args([
            "-q", "-sSLG", "--compressed", "--connect-timeout", "5",
            "--max-time", timeout, "--proto", "=https", "--proto-redir", "=https",
            "--max-redirs", "3", "--max-filesize", "15000000",
            "-w", "\n%{http_code}\n%header{retry-after}",
        ])
        .args(args).output().map_err(ApiError::upstream)?;

    let mut fields = output.stdout.rsplitn(3, |b| *b == b'\n');
    let retry = String::from_utf8_lossy(fields.next().unwrap_or_default());
    let code = fields.next().and_then(|b| std::str::from_utf8(b).ok())
        .and_then(|s| s.parse::<u16>().ok());

    if code == Some(429) { return Err(ApiError::limited(&retry)); }
    if !output.status.success() {
        return Err(ApiError::upstream(String::from_utf8_lossy(&output.stderr)));
    }
    if code != Some(200) {
        return Err(ApiError::upstream(format!("Archive returned HTTP {}", code.unwrap_or(0))));
    }
    fields.next().map(|b| b.to_vec())
        .ok_or_else(|| ApiError::upstream("Invalid archive response"))
}

fn key(value: impl Hash) -> String {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn job_path(cache: &Path) -> PathBuf {
    let id = NEXT_JOB.fetch_add(1, Ordering::Relaxed);
    cache.join(format!(".job-{}-{id}", std::process::id()))
}

fn save(cache: &Path, path: &Path, data: &[u8]) -> ApiResult<()> {
    let temp = job_path(cache);
    let result = fs::write(&temp, data).and_then(|_| fs::rename(&temp, path));
    let _ = fs::remove_file(temp);
    result.map_err(ApiError::internal)
}

#[derive(Clone, Copy)]
enum JsonKind { Lines, Array, Object }

impl JsonKind {
    fn valid(self, data: &[u8]) -> bool {
        match self {
            Self::Lines => std::str::from_utf8(data).is_ok_and(|text| {
                text.lines().filter(|s| !s.trim().is_empty()).all(|line| {
                    serde_json::from_str::<Value>(line).is_ok_and(|row| {
                        row["url"].is_string()
                            && (row["timestamp"].is_string() || row["timestamp"].is_number())
                    })
                })
            }),
            Self::Array => serde_json::from_slice::<Value>(data).is_ok_and(|v| v.is_array()),
            Self::Object => serde_json::from_slice::<Value>(data).is_ok_and(|v| v.is_object()),
        }
    }
}

fn index_request(
    cache: &Path, name: String, kind: JsonKind, archive: Archive,
    args: &[&str], timeout: &str,
) -> ApiResult<Vec<u8>> {
    let path = cache.join(name);
    let fresh = fs::metadata(&path).and_then(|m| m.modified())
        .ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age < TTL);

    if fresh {
        if let Ok(data) = fs::read(&path) {
            if kind.valid(&data) { return Ok(data); }
        }
    }

    let data = archive.request(|| curl(args, timeout))?;
    if !kind.valid(&data) { return Err(ApiError::upstream("Invalid archive index")); }
    let _ = save(cache, &path, &data);
    Ok(data)
}

fn search(cache: &Path, archive: Archive, url: &str, cursor: &str)
    -> ApiResult<(Vec<u8>, &'static str)>
{
    let query = format!("url={url}");
    let from = format!("from={cursor}");
    let id = key((url, cursor));
    let (name, kind, mime, mut args) = match archive {
        Archive::Arquivo => (
            format!("index-{id}.ndjson"), JsonKind::Lines, "application/x-ndjson",
            vec!["https://arquivo.pt/wayback/cdx", "--data-urlencode", &query,
                "-d", "output=json", "-d", "matchType=exact", "-d", "collapseTime=6",
                "-d", "filter==status:200", "-d", "filter=mime:html", "-d", "fields=timestamp,url"],
        ),
        Archive::Wayback => (
            format!("wayback-{id}.json"), JsonKind::Array, JSON,
            vec!["https://web.archive.org/cdx/search/cdx", "--data-urlencode", &query,
                "-d", "output=json", "-d", "matchType=exact", "-d", "collapse=timestamp:6",
                "-d", "filter=statuscode:200", "-d", "filter=mimetype:text/html", "-d", "fl=timestamp,original"],
        ),
    };
    if cursor == "first" { args.extend(["-d", "limit=12"]); }
    else if !cursor.is_empty() { args.extend(["-d", &from]); }

    let data = index_request(cache, name, kind, archive, &args, "35")?;
    if archive == Archive::Arquivo && cursor == "first" && data.iter().all(u8::is_ascii_whitespace) {
        return Err(ApiError::upstream("No Arquivo captures. Trying Wayback."));
    }
    Ok((data, mime))
}

fn lookup(cache: &Path, date: &str, url: &str) -> ApiResult<Vec<u8>> {
    let month = &date[..6];
    let query = format!("url={url}");
    let timestamp = format!("timestamp={month}15");
    index_request(cache, format!("lookup-{}.json", key((month, url))),
        JsonKind::Object, Archive::Wayback,
        &["https://archive.org/wayback/available", "--data-urlencode", &query,
            "-d", &timestamp], "20")
}

fn find_browser() -> Option<PathBuf> {
    if let Some(path) = env::var_os("WEBREPLAY_BROWSER").map(PathBuf::from) {
        if path.is_file() { return Some(path); }
    }
    for root in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        if let Some(root) = env::var_os(root).map(PathBuf::from) {
            for name in [r"Microsoft\Edge\Application\msedge.exe", r"Google\Chrome\Application\chrome.exe"] {
                let path = root.join(name);
                if path.is_file() { return Some(path); }
            }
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

fn render(browser: &Path, work: &Path, url: &str) -> ApiResult<Vec<u8>> {
    let screenshot = work.join("frame.png");
    let dom = work.join("page.html");
    let stdout = fs::File::create(&dom).map_err(ApiError::internal)?;
    let mut child = Command::new(browser)
        .args(["--headless", "--no-first-run", "--no-default-browser-check",
            "--disable-extensions", "--disable-background-networking", "--hide-scrollbars",
            "--window-size=1280,720", "--force-device-scale-factor=1", "--timeout=12000", "--dump-dom"])
        .arg(format!("--user-data-dir={}", work.join("profile").display()))
        .arg(format!("--screenshot={}", screenshot.display()))
        .arg(url).stdin(Stdio::null()).stdout(stdout).stderr(Stdio::null())
        .spawn().map_err(|e| ApiError::new(501, e))?;

    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(100)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ApiError::capture(result.err().map(|e| e.to_string())
                    .unwrap_or_else(|| "Browser timed out".into())));
            }
        }
    }

    let page = fs::read_to_string(dom).map_err(ApiError::capture)?.to_ascii_lowercase();
    let title = page.split_once("<title>").and_then(|(_, s)| s.split_once("</title>"))
        .map(|(s, _)| s.trim()).unwrap_or("");
    if title.contains("too many requests") || title == "429" || title.starts_with("429 ") {
        return Err(ApiError::limited(""));
    }
    if page.trim().is_empty() || page.contains("chrome-error://chromewebdata")
        || page.contains("id=\"main-frame-error\"")
        || page.contains("wayback machine has not archived that url")
        || ["403 forbidden", "404 not found", "502 bad gateway", "503 service unavailable",
            "504 gateway timeout", "wayback machine error"].iter().any(|s| title.contains(*s)) {
        return Err(ApiError::capture("Archive page failed to load"));
    }
    fs::read(screenshot).map_err(ApiError::capture)
}

fn wayback_screenshot(cache: &Path, date: &str, url: &str) -> ApiResult<Vec<u8>> {
    let browser = find_browser().ok_or_else(|| ApiError::new(501, "Wayback needs Edge or Chrome."))?;
    let work = job_path(cache);
    fs::create_dir(&work).map_err(ApiError::internal)?;
    let result = render(&browser, &work, &format!("https://web.archive.org/web/{date}if_/{url}"));
    let _ = fs::remove_dir_all(work);
    result
}

fn normalize_png(data: Vec<u8>) -> ApiResult<Vec<u8>> {
    let image = image::load_from_memory(&data).map_err(ApiError::upstream)?;
    let rgb = image.into_rgb8();
    if rgb.width() == 0 || rgb.height() == 0 { return Err(ApiError::upstream("Empty screenshot")); }
    let first = rgb.get_pixel(0, 0).0;
    let detail = rgb.pixels().filter(|pixel| {
        pixel.0.iter().zip(first).any(|(&a, b)| a.abs_diff(b) > 12)
    }).take(3).count();
    if detail < 3 { return Err(ApiError::upstream("Blank screenshot")); }
    if data.starts_with(PNG) { return Ok(data); }
    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(rgb).write_to(&mut png, image::ImageFormat::Png)
        .map_err(ApiError::internal)?;
    Ok(png.into_inner())
}

fn capture(cache: &Path, archive: Archive, date: &str, url: &str) -> ApiResult<String> {
    let gallery = GALLERY_ID.load(Ordering::Relaxed);

    archive.request(|| {
        let data = match archive {
            Archive::Arquivo => {
                let query = format!("url=https://arquivo.pt/noFrame/replay/{date}/{url}");
                curl(&["https://arquivo.pt/screenshot", "--data-urlencode", &query], "25")?
            }
            Archive::Wayback => wayback_screenshot(cache, date, url)?,
        };

        let png = normalize_png(data).map_err(|mut error| {
            if archive == Archive::Wayback && error.status == 502 {
                error.status = 422;
            }
            error
        })?;

        let id = NEXT_JOB.fetch_add(1, Ordering::Relaxed);
        let name = format!("{id:016x}.png");

        let mut images = SNAPSHOTS.lock().map_err(ApiError::internal)?;

        if gallery != GALLERY_ID.load(Ordering::Relaxed) {
            return Err(ApiError::new(409, "Gallery changed"));
        }

        images.insert(name.clone(), png);

        Ok(format!("/images/{name}"))
    })
}

fn valid_url(url: &str) -> bool {
    url.len() <= 4096
        && url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))
            .is_some_and(|rest| !rest.is_empty())
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn valid_month(date: &str) -> bool {
    date.len() >= 6 && date.bytes().all(|b| b.is_ascii_digit())
        && matches!(date[4..6].parse::<u8>(), Ok(1..=12))
}

fn dispatch(cache: &Path, route: &str, body: &str) -> ApiResult<(Vec<u8>, &'static str)> {
    let (first, second) = body.split_once('\n').unwrap_or((body, ""));
    let archive = if route.starts_with("/wayback-") { Archive::Wayback } else { Archive::Arquivo };

    match route {
        "/api" | "/wayback-api" => {
            if !valid_url(first) || !(second.is_empty() || second == "first"
                || (second.len() == 6 && valid_month(second))) {
                return Err(ApiError::new(400, "Invalid URL or date"));
            }

            if second == "first" {
                let mut images = SNAPSHOTS.lock().map_err(ApiError::internal)?;
                GALLERY_ID.fetch_add(1, Ordering::Relaxed);
                images.clear();
            }

            search(cache, archive, first, second)
        }

        "/lookup" | "/capture" | "/wayback-capture" => {
            if first.len() != 14 || !valid_month(first) || !valid_url(second) {
                return Err(ApiError::new(400, "Invalid snapshot"));
            }

            if route == "/lookup" {
                return Ok((lookup(cache, first, second)?, JSON));
            }

            Ok((capture(cache, archive, first, second)?.into_bytes(), TEXT))
        }

        _ => Err(ApiError::new(404, "Not found")),
    }
}

fn reply(req: Request, body: impl Into<Vec<u8>>, mime: &str, status: u16) {
    let _ = req.respond(Response::from_data(body)
        .with_header(Header::from_bytes("Content-Type", mime).unwrap())
        .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap())
        .with_header(Header::from_bytes("X-Content-Type-Options", "nosniff").unwrap())
        .with_status_code(status));
}

fn serve_image(req: Request, name: &str) {
    let data = match SNAPSHOTS.lock() {
        Ok(images) => images.get(name).cloned(),
        Err(_) => return reply(req, "Snapshot storage unavailable", TEXT, 500),
    };

    match data {
        Some(png) => reply(req, png, "image/png", 200),
        None => reply(req, "Not found", TEXT, 404),
    }
}

fn handle(mut req: Request, cache: &Path) {
    let route = req.url().to_owned();

    if !req.headers().iter().any(|h| h.field.equiv("Host")
        && matches!(h.value.as_str(), HOST | "localhost:8080")) {
        return reply(req, "Invalid host", TEXT, 403);
    }

    if req.method() == &Method::Get {
        if route == "/" {
            return reply(req, include_str!("index.html"), "text/html; charset=utf-8", 200);
        }

        if let Some(name) = route.strip_prefix("/images/") {
            return serve_image(req, name);
        }
    }

    if req.method() != &Method::Post {
        return reply(req, "Not found", TEXT, 404);
    }

    if !req.headers().iter().any(|h| h.field.equiv("X-WebReplay") && h.value.as_str() == "1") {
        return reply(req, "Forbidden", TEXT, 403);
    }

    let mut body = String::new();

    if req.as_reader().take(8193).read_to_string(&mut body).is_err() || body.len() > 8192 {
        return reply(req, "Invalid request", TEXT, 400);
    }

    match dispatch(cache, &route, &body) {
        Ok((data, mime)) => reply(req, data, mime, 200),
        Err(error) => reply(req, error.message, TEXT, error.status),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let cache = env::current_dir()?.join("cache/arquivo");

    fs::create_dir_all(&cache)?;

    let server = Server::http(HOST)?;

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
                for req in server.incoming_requests() {
                    handle(req, &cache);
                }
            });
        }
    });

    Ok(())
}
