<div align="center">

# WebReplay

A lightweight web history explorer written in Rust.

View, compare and export archived websites through a chronological timeline of monthly screenshots.

![Rust](https://img.shields.io/badge/Rust-101010?style=for-the-badge&logo=rust&logoColor=white)
![HTML](https://img.shields.io/badge/HTML-101010?style=for-the-badge&logo=html5&logoColor=white)
![CSS](https://img.shields.io/badge/CSS-101010?style=for-the-badge&logo=css&logoColor=white)
![JavaScript](https://img.shields.io/badge/JavaScript-101010?style=for-the-badge&logo=javascript&logoColor=white)

[Features](#features) · [Installation](#installation) · [Architecture](#architecture) · [Exports](#exports) · [Dependencies](#dependencies)

</div>

---

## Overview

WebReplay retrieves historical website snapshots from public web archives and displays them in a chronological screenshot gallery.

It uses Arquivo.pt as its primary archive provider, with the Wayback Machine as an automatic fallback.

Snapshots can be compared side by side, downloaded individually or exported as documents and presentations.

## Features

| Feature | Description |
| :--- | :--- |
| Monthly snapshots | Historical captures organized by year and month. |
| Screenshots | Static images of archived websites. |
| Snapshot comparison | Compare any two captured months side by side. |
| PNG downloads | Download individual snapshots in their original resolution. |
| PDF export | Export the entire timeline as a PDF document. |
| PPTX export | Generate PowerPoint presentations containing historical snapshots. |
| Presentation viewer | Open generated presentations through an external browser-based viewer. |
| Archive fallback | Automatically switches providers when necessary. |
| Rate limit handling | Request cooldowns and retries for temporary server errors. |
| Temporary storage | Stores snapshots in memory without persistent screenshot caching. |
| Index caching | Caches archive indexes for 24 hours to improve retrieval speed. |
| Capture validation | Skips invalid and blank screenshots. |
| Progressive loading | Displays screenshots as they become available. |
| Capture cancellation | Stop retrieval and retain successfully loaded snapshots. |
| Minimal interface | Black-and-white chronological gallery. |

## Installation

### Requirements

- [Rust and Cargo](https://rustup.rs/)
- [cURL](https://curl.se/)
- Microsoft Edge or Google Chrome for fallback captures
- An internet connection

### Running

```sh
cargo run --release
```

The application automatically opens in your default browser.

```text
http://127.0.0.1:8080
```

### Building

```sh
cargo build --release
```

### Checking

```sh
cargo check
```

## Architecture

```mermaid
flowchart TD
    A[Frontend] --> B[Rust HTTP Server]
    B --> C{Cached Archive Index}
    C -->|Available| F[Snapshot Retrieval]
    C -->|Unavailable| D[Archive Index Request]
    D --> F
    F --> G[Arquivo.pt]
    G -->|Unavailable| H[Wayback Machine]
    H --> I[Headless Chromium]
    G --> J[Image Validation]
    I --> J
    J --> K[Temporary Memory Storage]
    K --> L[Gallery]
    L --> M[Comparison]
    L --> N[PNG Download]
    L --> O[PDF Export]
    L --> P[PPTX Export]
    P --> Q[External Presentation Viewer]
```

WebReplay uses a lightweight Rust HTTP server and a frontend built with native HTML, CSS and JavaScript.

Arquivo.pt provides screenshots directly through its screenshot service. When necessary, the Wayback Machine fallback renders archived websites using a headless Chromium browser.

The application does not require a database or frontend framework.

## Project structure

```text
webreplay/
├── src/
│   ├── main.rs
│   └── index.html
├── cache/
├── Cargo.toml
├── Cargo.lock
├── LICENSE
└── README.md
```

| Path | Description |
| :--- | :--- |
| `src/main.rs` | Backend, HTTP server and archive integration. |
| `src/index.html` | Frontend, styling, comparison and export functionality. |
| `cache/` | Cached archive indexes and temporary rendering files. |
| `Cargo.toml` | Package configuration and dependencies. |
| `Cargo.lock` | Locked dependency versions. |

## Exports

| Format | Description |
| :--- | :--- |
| PNG | Download an individual historical screenshot. |
| PDF | Export captured snapshots as a multi-page document. |
| PPTX | Generate a presentation containing the captured snapshots. |

PDF and PowerPoint exports preserve screenshot resolution without unnecessary lossy compression.

PowerPoint presentations can be downloaded or opened through [Insuite Office](https://office.inled.es/), an external browser-based document viewer.

## Technologies

<div align="center">

<a href="https://www.rust-lang.org/">
    <img src="https://raw.githubusercontent.com/tandpfun/skill-icons/main/icons/Rust.svg" width="50" alt="Rust">
</a>
&nbsp;
<a href="https://developer.mozilla.org/en-US/docs/Web/HTML">
    <img src="https://raw.githubusercontent.com/tandpfun/skill-icons/main/icons/HTML.svg" width="50" alt="HTML">
</a>
&nbsp;
<a href="https://developer.mozilla.org/en-US/docs/Web/CSS">
    <img src="https://raw.githubusercontent.com/tandpfun/skill-icons/main/icons/CSS.svg" width="50" alt="CSS">
</a>
&nbsp;
<a href="https://developer.mozilla.org/en-US/docs/Web/JavaScript">
    <img src="https://raw.githubusercontent.com/tandpfun/skill-icons/main/icons/JavaScript.svg" width="50" alt="JavaScript">
</a>

</div>

## Dependencies

[![tiny_http](https://img.shields.io/crates/v/tiny_http?style=flat-square&color=black&label=tiny_http)](https://crates.io/crates/tiny_http)
[![image](https://img.shields.io/crates/v/image?style=flat-square&color=black&label=image)](https://crates.io/crates/image)
[![httpdate](https://img.shields.io/crates/v/httpdate?style=flat-square&color=black&label=httpdate)](https://crates.io/crates/httpdate)
[![serde_json](https://img.shields.io/crates/v/serde_json?style=flat-square&color=black&label=serde_json)](https://crates.io/crates/serde_json)

| Crate | Purpose |
| :--- | :--- |
| [`tiny_http`](https://crates.io/crates/tiny_http) | Local HTTP server. |
| [`image`](https://crates.io/crates/image) | Image processing and validation. |
| [`httpdate`](https://crates.io/crates/httpdate) | HTTP date and cooldown parsing. |
| [`serde_json`](https://crates.io/crates/serde_json) | Archive response parsing and validation. |

## Archive providers

| Provider | Usage |
| :--- | :--- |
| [Arquivo.pt](https://arquivo.pt/) | Primary archive and screenshot provider. |
| [Wayback Machine](https://web.archive.org/) | Secondary archive provider. |

## Storage and privacy

WebReplay runs locally and does not require an account.

- Snapshots are temporarily stored in memory.
- Starting a new search clears previously loaded snapshots.
- Screenshots are not permanently cached by WebReplay.
- Archive indexes are cached locally for 24 hours.
- Temporary browser rendering files are removed after capture.
- Opening presentations through Insuite Office transfers the generated presentation to the external service.

## Limitations

Snapshot availability, image quality and retrieval speed depend on the archive providers.

Historical websites may contain missing stylesheets, scripts, fonts or images that were not preserved by the original archive.

Missing or invalid captures are skipped. Archive rate limits may temporarily interrupt snapshot retrieval.

External presentation viewing depends on service availability and browser compatibility.

## Contributing

Issues, pull requests and feature suggestions are welcome.

## License

WebReplay is licensed under the [MIT License](LICENSE).
