//! Download and SHA-256 verify GigaAM model files into ~/.deepvoice/models.
//! Runs on a dedicated thread; the UI only receives light-weight progress
//! messages and remains responsive.

use crate::settings::ModelDefinition;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum DownloadEvent {
    Progress {
        model_id: String,
        file: String,
        done: u64,
        total: u64,
    },
    Finished {
        model_id: String,
        result: Result<(), String>,
    },
}

pub fn start(model: ModelDefinition, tx: Sender<DownloadEvent>) {
    thread::Builder::new()
        .name("deepvoice-model-download".into())
        .spawn(move || {
            let result = download_model(&model, &tx);
            let _ = tx.send(DownloadEvent::Finished {
                model_id: model.id.clone(),
                result,
            });
        })
        .expect("spawn model downloader");
}

fn download_model(model: &ModelDefinition, tx: &Sender<DownloadEvent>) -> Result<(), String> {
    let dir = model.dir();
    fs::create_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let total = model.total_bytes().max(1);
    let mut done = 0u64;
    for file in &model.files {
        let dest = dir.join(&file.name);
        let already_ok = fs::metadata(&dest).is_ok_and(|meta| meta.len() == file.size_bytes)
            && file_sha256(&dest).is_ok_and(|hash| hash == file.sha256);
        if already_ok {
            done = done.saturating_add(file.size_bytes);
            let _ = tx.send(DownloadEvent::Progress {
                model_id: model.id.clone(),
                file: file.name.clone(),
                done,
                total,
            });
            continue;
        }
        let part = dir.join(format!("{}.part", file.name));
        let _ = fs::remove_file(&part);
        let response = ureq::get(&file.url)
            .call()
            .map_err(|err| format!("{} ({})", file.name, err))?;
        let mut body = response.into_body();
        let mut reader = body.as_reader();
        let mut writer = BufWriter::new(
            File::create(&part).map_err(|err| format!("{}: {err}", part.display()))?,
        );
        let mut hasher = Sha256::new();
        let mut file_done = 0u64;
        let mut buffer = vec![0u8; 128 * 1024];
        let mut last_emit = Instant::now();
        loop {
            let read = reader
                .read(&mut buffer)
                .map_err(|err| format!("{}: {err}", file.name))?;
            if read == 0 {
                break;
            }
            writer
                .write_all(&buffer[..read])
                .map_err(|err| format!("{}: {err}", part.display()))?;
            hasher.update(&buffer[..read]);
            file_done += read as u64;
            if last_emit.elapsed() >= Duration::from_millis(120) {
                let _ = tx.send(DownloadEvent::Progress {
                    model_id: model.id.clone(),
                    file: file.name.clone(),
                    done: done.saturating_add(file_done),
                    total,
                });
                last_emit = Instant::now();
            }
        }
        writer
            .flush()
            .map_err(|err| format!("{}: {err}", part.display()))?;
        drop(writer);
        let hash = hex_digest(hasher.finalize());
        if !hash.eq_ignore_ascii_case(&file.sha256) {
            let _ = fs::remove_file(&part);
            return Err(format!(
                "SHA-256 mismatch in {}: expected {}, got {hash}",
                file.name, file.sha256
            ));
        }
        if file_done != file.size_bytes {
            let _ = fs::remove_file(&part);
            return Err(format!(
                "Unexpected size for {}: expected {} bytes, got {file_done}",
                file.name, file.size_bytes
            ));
        }
        fs::rename(&part, &dest).map_err(|err| format!("{}: {err}", dest.display()))?;
        done = done.saturating_add(file_done);
        let _ = tx.send(DownloadEvent::Progress {
            model_id: model.id.clone(),
            file: file.name.clone(),
            done,
            total,
        });
    }
    Ok(())
}

fn file_sha256(path: &std::path::Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 128 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex_digest(hasher.finalize()))
}

fn hex_digest(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_file_checksums_are_full_length() {
        let catalog = crate::settings::ModelCatalog::load();
        let model = &catalog.models[0];
        assert!(model.files.iter().all(|file| file.sha256.len() == 64));
        assert!(model.total_bytes() > 200_000_000);
    }
}
