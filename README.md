<div align="center">

# WebReplay

A lightweight web history explorer written in Rust.

View archived websites as a chronological timeline of monthly screenshots.

![Rust](https://img.shields.io/badge/Rust-101010?style=for-the-badge&logo=rust&logoColor=white)
![HTML](https://img.shields.io/badge/HTML-101010?style=for-the-badge&logo=html5&logoColor=white)
![CSS](https://img.shields.io/badge/CSS-101010?style=for-the-badge&logo=css&logoColor=white)
![JavaScript](https://img.shields.io/badge/JavaScript-101010?style=for-the-badge&logo=javascript&logoColor=white)

[Features](#features) · [Installation](#installation) · [Architecture](#architecture) · [Dependencies](#dependencies)

</div>

---

## Overview

WebReplay retrieves historical website snapshots from public web archives and displays them in a chronological screenshot gallery.

It uses Arquivo.pt as its primary archive provider, with the Wayback Machine as an automatic fallback.

## Features

| Feature | Description |
| :--- | :--- |
| Monthly snapshots | Historical captures organized by year and month. |
| Screenshots | Static images of archived websites. |
| Archive fallback | Automatically switches providers when necessary. |
| Rate limit handling | Request cooldowns and automatic retries. |
| Persistent caching | Stores screenshots and archive indexes locally. |
| Capture validation | Skips invalid and blank screenshots. |
| Progressive loading | Displays screenshots as they become available. |
| Minimal interface | Black-and-white chronological gallery. |

## Installation

### Requirements

- [Rust and Cargo](https://rustup.rs/)
- [cURL](https://curl.se/)
- Microsoft Edge or Google Chrome for fallback captures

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
    B --> C{Cache}
    C -->|Cached| G[Gallery]
    C -->|Not cached| D[Arquivo.pt]
    D -->|Unavailable| E[Wayback Machine]
    D --> F[Image Validation]
    E --> F
    F --> G
    F --> H[Save to Cache]
```

## Project structure

```text
webreplay/
├── src/
│   ├── main.rs
│   └── index.html
├── cache/
├── Cargo.toml
├── Cargo.lock
└── README.md
```

| Path | Description |
| :--- | :--- |
| `src/main.rs` | Backend, HTTP server and archive integration. |
| `src/index.html` | Frontend, styling and client-side logic. |
| `cache/` | Locally cached screenshots and archive indexes. |
| `Cargo.toml` | Package configuration and dependencies. |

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

| Crate | Purpose |
| :--- | :--- |
| [`tiny_http`](https://crates.io/crates/tiny_http) | Local HTTP server. |
| [`image`](https://crates.io/crates/image) | Image processing and validation. |
| [`httpdate`](https://crates.io/crates/httpdate) | HTTP date and cooldown parsing. |

## Archive providers

| Provider | Usage |
| :--- | :--- |
| [Arquivo.pt](https://arquivo.pt/) | Primary archive and screenshot provider. |
| [Wayback Machine](https://web.archive.org/) | Secondary archive provider. |

## Limitations

Snapshot availability, image quality and retrieval speed depend on the archive providers. Missing or invalid captures are skipped.

## Contributing

Issues and pull requests are welcome.
