# script-tts

Convert a UTF-8 Markdown narration script into one WAV file per section using DeepSeek TTS.

## Setup

Install a recent stable Rust toolchain with Cargo. In the project directory, create `.env` from the example if you do not already have one.

```sh
cp .env.example .env
```

Set `TTS_API_KEY` in `.env` to your DeepSeek API key. The tool reads `.env` from the current working directory. An existing `TTS_API_KEY` environment variable takes precedence.

## Usage

```sh
cargo run --locked -- --input data/input/script.md --output data/output
```

Use `--help` to see the available arguments. The input must be an existing file. The tool creates a missing output directory, including missing parents. An existing output directory must be empty, including hidden entries.

## Build an executable

From the project directory, build an optimized executable with Cargo.

```sh
cargo build --release --locked
```

Cargo writes the executable to `target/release/script-tts` on Linux and macOS and to `target/release/script-tts.exe` on Windows. Run the executable directly from the project directory to use the local `.env`.

```sh
./target/release/script-tts --input data/input/script.md --output data/output
```

If you already ran the usage example, choose a new output directory or use an empty one.

## Script format

```markdown
# Video title

## Opening

Welcome to the tutorial.

## Introduction

This section can span multiple lines.

It can also have several paragraphs.
```

Use `## ` at the start of a line to open a section. Other heading levels and headings underlined with `=` or `-` are skipped. Text before the first section is skipped. The narration body is plain text, with internal line breaks preserved. A script must contain at least one section, and every section must have a title and narration.

Filenames use the form `<number>_<title>.wav`, starting at 1. The sample script generates `1_开头.wav`, `2_引言.wav`, and `3_结语.wav`. A script with 10 sections starts at `01`. Unicode titles are preserved. Filename punctuation reserved by common filesystems and control characters become underscores. Trailing spaces and periods are removed, and the filename is limited to 255 UTF-8 bytes. If the resulting title is empty, the filename uses `section`.

## Synthesis

The tool sends one request per section with the `stella` voice and streams the audio to disk. Up to four requests run concurrently by default. Set `--concurrency COUNT` to change the limit, or use `--concurrency 1` to process sections sequentially. If DeepSeek returns HTTP 429, reduce concurrency to account for other requests using the same account.

DeepSeek automatically detects the language. Each section is limited to 10,000 billed characters and 64 KiB of JSON. The tool checks all sections before sending requests. Split text across additional `##` sections if it exceeds a limit. [DeepSeek TTS guide](https://api-docs.deepseek.com/zh-cn/guides/tts/)

WAV files are staged in the output directory and published in script order after every section has been synthesized. An API or stream failure cleans up staged files. DeepSeek may still bill for completed requests if another section fails.

## Development

`src/script.rs` parses the script into ordered `SpeechSegment` values. `src/tts.rs` defines the provider interface and DeepSeek adapter. `src/output.rs` handles filenames and file publication.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```
