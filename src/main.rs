mod output;
mod script;
mod tts;

use std::{env, fs, io, num::NonZeroUsize, path::PathBuf, process::ExitCode};

use anyhow::{Context, Result, ensure};
use clap::Parser;

use crate::tts::{DeepSeek, TtsProvider};

#[derive(Parser)]
#[command(
    version,
    about = "Turn Markdown script sections into narrated WAV files."
)]
struct Args {
    /// Path to the UTF-8 Markdown script.
    #[arg(short, long, value_name = "FILE")]
    input: PathBuf,

    /// Path to an empty or new output directory.
    #[arg(short, long, value_name = "DIRECTORY")]
    output: PathBuf,

    /// Maximum number of simultaneous synthesis requests.
    #[arg(long, default_value = "4", value_name = "COUNT")]
    concurrency: NonZeroUsize,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("Cannot initialize the async runtime")
        .and_then(|runtime| runtime.block_on(run(args)));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: Args) -> Result<()> {
    let input = &args.input;
    let metadata =
        fs::metadata(input).with_context(|| format!("Cannot open input {}", input.display()))?;
    ensure!(
        metadata.is_file(),
        "Input is not a file: {}",
        input.display()
    );
    let markdown = fs::read_to_string(input)
        .with_context(|| format!("Cannot read {} as UTF-8", input.display()))?;
    output::check_directory(&args.output)?;
    let segments = script::parse(&markdown)?;

    let provider = DeepSeek::new(api_key()?)?;
    for segment in &segments {
        provider
            .validate(segment)
            .with_context(|| format!("Invalid text in section {:?}", segment.title))?;
    }
    output::render(&args.output, &segments, &provider, args.concurrency).await?;
    println!(
        "Wrote {} WAV file(s) to {}.",
        segments.len(),
        args.output.display()
    );
    Ok(())
}

fn api_key() -> Result<String> {
    match dotenvy::from_path(".env") {
        Ok(()) => {}
        Err(dotenvy::Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => anyhow::bail!("Cannot load .env; check its permissions and syntax"),
    }
    let key = env::var("TTS_API_KEY").context("Set TTS_API_KEY in .env or the environment")?;
    let key = key.trim();
    ensure!(!key.is_empty(), "TTS_API_KEY is empty");
    Ok(key.to_owned())
}
