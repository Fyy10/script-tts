mod output;
mod polish;
mod script;
mod tts;

use std::{env, fs, io, num::NonZeroUsize, path::PathBuf, process::ExitCode};

use anyhow::{Context, Result, ensure};
use clap::Parser;

use crate::tts::DeepSeek;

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

    /// Maximum number of sections being polished or synthesized at once.
    #[arg(long, default_value = "4", value_name = "COUNT")]
    concurrency: NonZeroUsize,

    /// Skip LLM punctuation and line break editing.
    #[arg(long)]
    no_polish: bool,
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
    let section_count = segments.len();

    load_env()?;
    let provider = DeepSeek::new(api_key("TTS_API_KEY")?)?;
    let polisher = if args.no_polish {
        None
    } else {
        Some(polish::deepseek::DeepSeek::new(api_key("LLM_API_KEY")?)?)
    };
    output::render(
        &args.output,
        segments,
        &provider,
        polisher.as_ref(),
        args.concurrency,
    )
    .await?;
    println!(
        "Wrote {section_count} WAV file(s) to {}.",
        args.output.display()
    );
    Ok(())
}

fn load_env() -> Result<()> {
    match dotenvy::from_path(".env") {
        Ok(()) => Ok(()),
        Err(dotenvy::Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => anyhow::bail!("Cannot load .env; check its permissions and syntax"),
    }
}

fn api_key(name: &str) -> Result<String> {
    let key = env::var(name).with_context(|| format!("Set {name} in .env or the environment"))?;
    let key = key.trim();
    ensure!(!key.is_empty(), "{name} is empty");
    Ok(key.to_owned())
}
