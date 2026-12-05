use std::{
    ffi::OsStr,
    fs, io,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use futures_util::{StreamExt, TryStreamExt, stream};
use tempfile::{NamedTempFile, TempPath};
use tokio::{fs::File, io::AsyncWriteExt};

use crate::{
    polish::{Polisher, polish_section},
    script::SpeechSegment,
    tts::TtsProvider,
};

pub fn check_directory(directory: &Path) -> Result<()> {
    match fs::metadata(directory) {
        Ok(metadata) => {
            ensure!(
                metadata.is_dir(),
                "Output path is not a directory: {}",
                directory.display()
            );
            ensure_only_entry(directory, None)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("Cannot access {}", directory.display())),
    }
}

fn ensure_only_entry(directory: &Path, allowed: Option<&OsStr>) -> Result<()> {
    let entries =
        fs::read_dir(directory).with_context(|| format!("Cannot list {}", directory.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("Cannot list {}", directory.display()))?;
        ensure!(
            allowed.is_some_and(|name| entry.file_name() == name),
            "Output directory is not empty: {}",
            directory.display()
        );
    }
    Ok(())
}

pub async fn render(
    directory: &Path,
    segments: Vec<SpeechSegment>,
    provider: &impl TtsProvider,
    polisher: Option<&impl Polisher>,
    concurrency: NonZeroUsize,
) -> Result<()> {
    if polisher.is_none() {
        for segment in &segments {
            validate_section(provider, segment)?;
        }
    }

    fs::create_dir_all(directory)
        .with_context(|| format!("Cannot create output directory {}", directory.display()))?;
    let staging = tempfile::Builder::new()
        .prefix(".script-tts-")
        .tempdir_in(directory)
        .context("Cannot create a temporary output directory")?;
    ensure_only_entry(directory, staging.path().file_name())?;

    let width = segments.len().to_string().len();
    let staging_path = staging.path();
    let mut staged: Vec<_> = stream::iter(segments.into_iter().enumerate())
        .map(|(index, mut segment)| async move {
            if let Some(polisher) = polisher {
                polish_section(&mut segment, index + 1, polisher).await?;
                validate_section(provider, &segment)?;
            }
            let (file, path) = NamedTempFile::new_in(staging_path)
                .context("Cannot create a temporary WAV file")?
                .into_parts();
            let mut file = File::from_std(file);
            provider
                .synthesize_wav(&segment, &mut file)
                .await
                .with_context(|| format!("Cannot synthesize section {:?}", segment.title))?;
            file.flush()
                .await
                .context("Cannot flush a temporary WAV file")?;
            let name = wav_filename(index + 1, width, &segment.title);
            Ok::<_, anyhow::Error>((index, path, name))
        })
        .buffer_unordered(concurrency.get())
        .try_collect()
        .await?;
    staged.sort_unstable_by_key(|(index, _, _)| *index);

    ensure_only_entry(directory, staging.path().file_name())?;
    publish(
        directory,
        staged.into_iter().map(|(_, path, name)| (path, name)),
    )
}

fn validate_section(provider: &impl TtsProvider, segment: &SpeechSegment) -> Result<()> {
    provider
        .validate(segment)
        .with_context(|| format!("Invalid text in section {:?}", segment.title))
}

fn publish(
    directory: &Path,
    staged: impl ExactSizeIterator<Item = (TempPath, String)>,
) -> Result<()> {
    let mut published: Vec<PathBuf> = Vec::with_capacity(staged.len());
    for (temp_path, name) in staged {
        let path = directory.join(name);
        if let Err(error) = temp_path.persist_noclobber(&path) {
            for prior in published {
                if let Err(cleanup_error) = fs::remove_file(&prior) {
                    eprintln!("Error removing {}: {cleanup_error}", prior.display());
                }
            }
            return Err(error.error).with_context(|| format!("Cannot save {}", path.display()));
        }
        published.push(path);
    }
    Ok(())
}

fn wav_filename(number: usize, width: usize, title: &str) -> String {
    let prefix = format!("{number:0width$}_");
    let max_title_bytes = 255 - prefix.len() - ".wav".len();
    let safe_title: String = title
        .chars()
        .map(|character| {
            if character.is_control() || "<>:\"/\\|?*".contains(character) {
                '_'
            } else {
                character
            }
        })
        .collect();
    let safe_title = safe_title[..safe_title.floor_char_boundary(max_title_bytes)]
        .trim_end_matches(|character: char| character.is_whitespace() || character == '.');
    let safe_title = if safe_title.is_empty() {
        "section"
    } else {
        safe_title
    };
    format!("{prefix}{safe_title}.wav")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, time::Duration};
    use tokio::{io::AsyncWrite, runtime::Runtime, sync::Notify, time::timeout};

    fn runtime() -> Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
    }

    struct MockProvider;
    struct FailingPolisher;

    impl Polisher for FailingPolisher {
        async fn polish(&self, title: &str, text: &str) -> Result<String> {
            ensure!(title != "Fail", "Mock polishing failed");
            Ok(text.to_owned())
        }
    }

    impl TtsProvider for MockProvider {
        fn validate(&self, _segment: &SpeechSegment) -> Result<()> {
            Ok(())
        }

        async fn synthesize_wav(
            &self,
            segment: &SpeechSegment,
            output: &mut (dyn AsyncWrite + Unpin),
        ) -> Result<()> {
            output.write_all(segment.text.as_bytes()).await?;
            ensure!(segment.title != "Fail", "Mock synthesis failed");
            Ok(())
        }
    }

    #[test]
    fn renders_one_file_per_heading() {
        let parent = tempfile::tempdir().unwrap();
        let destination = parent.path().join("nested/output");
        let segments =
            crate::script::parse("## 开头\nFirst.\n## 引言\nSecond.\n## 结语\nThird.").unwrap();
        runtime()
            .block_on(render(
                &destination,
                segments,
                &MockProvider,
                None::<&FailingPolisher>,
                NonZeroUsize::new(1).unwrap(),
            ))
            .unwrap();

        for (index, (title, text)) in [("开头", "First."), ("引言", "Second."), ("结语", "Third.")]
            .into_iter()
            .enumerate()
        {
            let filename = format!("{}_{title}.wav", index + 1);
            assert_eq!(
                fs::read_to_string(destination.join(filename)).unwrap(),
                text
            );
        }
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 3);
        assert!(check_directory(&destination).is_err());
    }

    #[test]
    fn removes_staged_files_if_a_later_section_fails() {
        let destination = tempfile::tempdir().unwrap();
        let segments = crate::script::parse("## First\nText\n## Fail\nMore text").unwrap();

        assert!(
            runtime()
                .block_on(render(
                    destination.path(),
                    segments,
                    &MockProvider,
                    None::<&FailingPolisher>,
                    NonZeroUsize::new(2).unwrap(),
                ))
                .is_err()
        );
        check_directory(destination.path()).unwrap();
    }

    #[test]
    fn removes_staged_audio_if_polishing_a_later_section_fails() {
        let destination = tempfile::tempdir().unwrap();
        let segments = crate::script::parse("## First\nText\n## Fail\nMore text").unwrap();
        let error = runtime()
            .block_on(render(
                destination.path(),
                segments,
                &MockProvider,
                Some(&FailingPolisher),
                NonZeroUsize::new(1).unwrap(),
            ))
            .unwrap_err();
        assert!(format!("{error:#}").contains("Mock polishing failed"));
        check_directory(destination.path()).unwrap();
    }

    #[test]
    fn starts_synthesis_while_another_section_is_still_polishing() {
        #[derive(Default)]
        struct CoordinatedProviders {
            second_polish_started: Notify,
            first_synthesis_started: Notify,
        }

        impl Polisher for CoordinatedProviders {
            async fn polish(&self, title: &str, text: &str) -> Result<String> {
                if title == "First" {
                    self.second_polish_started.notified().await;
                } else {
                    self.second_polish_started.notify_one();
                    self.first_synthesis_started.notified().await;
                }
                Ok(format!("{text}."))
            }
        }

        impl TtsProvider for CoordinatedProviders {
            fn validate(&self, segment: &SpeechSegment) -> Result<()> {
                ensure!(segment.text.ends_with('.'), "Expected polished text");
                Ok(())
            }

            async fn synthesize_wav(
                &self,
                segment: &SpeechSegment,
                output: &mut (dyn AsyncWrite + Unpin),
            ) -> Result<()> {
                if segment.title == "First" {
                    self.first_synthesis_started.notify_one();
                }
                output.write_all(segment.text.as_bytes()).await?;
                Ok(())
            }
        }

        let destination = tempfile::tempdir().unwrap();
        let segments = crate::script::parse("## First\nOne\n## Second\nTwo").unwrap();
        let providers = CoordinatedProviders::default();
        runtime().block_on(async {
            timeout(
                Duration::from_secs(5),
                render(
                    destination.path(),
                    segments,
                    &providers,
                    Some(&providers),
                    NonZeroUsize::new(2).unwrap(),
                ),
            )
            .await
            .expect("Polishing and synthesis did not overlap")
            .unwrap();
        });
        assert_eq!(
            fs::read_to_string(destination.path().join("1_First.wav")).unwrap(),
            "One."
        );
        assert_eq!(
            fs::read_to_string(destination.path().join("2_Second.wav")).unwrap(),
            "Two."
        );
    }

    #[test]
    fn refills_concurrent_slots_and_preserves_script_order() {
        #[derive(Default)]
        struct CoordinatedProvider {
            first_started: Notify,
            third_started: Notify,
            second_finished: Cell<bool>,
        }

        impl TtsProvider for CoordinatedProvider {
            fn validate(&self, _segment: &SpeechSegment) -> Result<()> {
                Ok(())
            }

            async fn synthesize_wav(
                &self,
                segment: &SpeechSegment,
                output: &mut (dyn AsyncWrite + Unpin),
            ) -> Result<()> {
                match segment.title.as_str() {
                    "First" => {
                        self.first_started.notify_one();
                        self.third_started.notified().await;
                    }
                    "Second" => {
                        self.first_started.notified().await;
                        output.write_all(segment.text.as_bytes()).await?;
                        self.second_finished.set(true);
                        return Ok(());
                    }
                    "Third" => {
                        assert!(self.second_finished.get());
                        self.third_started.notify_one();
                    }
                    title => panic!("Unexpected section {title:?}"),
                }
                output.write_all(segment.text.as_bytes()).await?;
                Ok(())
            }
        }

        let destination = tempfile::tempdir().unwrap();
        let segments =
            crate::script::parse("## First\nOne\n## Second\nTwo\n## Third\nThree").unwrap();
        runtime().block_on(async {
            timeout(
                Duration::from_secs(5),
                render(
                    destination.path(),
                    segments,
                    &CoordinatedProvider::default(),
                    None::<&FailingPolisher>,
                    NonZeroUsize::new(2).unwrap(),
                ),
            )
            .await
            .expect("Synthesis did not refill the available slot")
            .unwrap();
        });
        for (index, (title, text)) in [("First", "One"), ("Second", "Two"), ("Third", "Three")]
            .into_iter()
            .enumerate()
        {
            let name = format!("{}_{title}.wav", index + 1);
            assert_eq!(
                fs::read_to_string(destination.path().join(name)).unwrap(),
                text,
            );
        }
    }

    #[test]
    fn pads_numbers_and_sanitizes_titles_without_breaking_utf8() {
        assert_eq!(wav_filename(1, 2, "开头/引言."), "01_开头_引言.wav");
        let long_name = wav_filename(10, 2, &"汉".repeat(100));
        assert!(long_name.len() <= 255);
        assert!(long_name.ends_with("汉.wav"));
    }
}
