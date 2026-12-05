# script-tts

Convert a UTF-8 Markdown narration script into one WAV file per section using DeepSeek TTS.

## Setup

Install a recent stable Rust toolchain with Cargo. In the project directory, create `.env` from the example if you do not already have one.

```sh
cp .env.example .env
```

Set `TTS_API_KEY` in `.env` for DeepSeek TTS and `LLM_API_KEY` for DeepSeek narration polishing. The tool reads `.env` from the current working directory. Existing environment variables take precedence. When using `--no-polish`, only `TTS_API_KEY` is required.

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

## Narration polishing

By default, the tool sends each section title and body to `deepseek-flash` through the DeepSeek chat API before synthesizing that section. The prompt asks the model to infer terms and phrases from context and to use the source language's punctuation conventions. The model can edit supported pause punctuation and quotation marks, including adding a matching pair around a term or name that should be read as a unit. It can also edit line breaks, including replacing a line break with an ordinary space when joining words on adjacent lines. The validator preserves all other characters and protects punctuation inside numbers and ASCII words. If an edit fails validation, the tool warns and uses that section's original text. An LLM request or response error aborts the run and discards staged audio. The input file is read-only.

If the model inserts spaces between a Han character and an adjacent ASCII letter or digit, the tool can remove those extra spaces and validate the edit again. This preserves punctuation improvements while keeping the original spacing.

Polishing diagnostics go to standard error. A rejected edit produces one block with the section number and title, the reason, and both the full original narration and the rejected edit. Newlines and tabs appear as `\n` and `\t` so whitespace changes are visible. The warning gives UTF-8 byte offsets for the first mismatch when available. DeepSeek errors identify the model and report the HTTP status, completion failure, or JSON parse location when available. Diagnostics omit API credentials and raw HTTP bodies.

Use `--no-polish` to synthesize the original narration directly.

```sh
cargo run --locked -- --input data/input/script.md --output data/output --no-polish
```

## Synthesis

The tool sends one synthesis request per section with the `stella` voice and streams the audio to disk. Each section starts synthesis as soon as its own polish and validation complete. Up to four sections are active at once by default, with each section using one slot for both stages. Set `--concurrency COUNT` to change the limit, or use `--concurrency 1` to process sections sequentially. If DeepSeek returns HTTP 429, reduce concurrency to account for other requests using the same account.

DeepSeek automatically detects the language. Each section is limited to 10,000 billed characters and 64 KiB of JSON. The tool checks each section's text before synthesis. With `--no-polish`, it checks every section before sending any synthesis requests. Split text across additional `##` sections if it exceeds a limit. [DeepSeek TTS guide](https://api-docs.deepseek.com/zh-cn/guides/tts/)

WAV files are staged in the output directory and published in script order after every section has been synthesized. An API or stream failure cleans up staged files. DeepSeek may still bill for completed requests if another section fails.

## Development

`src/script.rs` parses the script into ordered `SpeechSegment` values. `src/polish.rs` defines the LLM provider interface and validates punctuation and line break edits. `src/polish/deepseek.rs` adapts the DeepSeek chat API. `src/tts.rs` defines the speech provider interface and DeepSeek speech adapter. `src/output.rs` handles filenames and file publication.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```
