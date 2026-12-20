//! A scripted Workspace for harness tests: one record log and one blob store shared by any
//! number of Installations (plan decision D5).
//!
//! Each Installation is an SDK harness with scripted record-log, blobs and principals
//! capabilities. An append adds a record to the shared log, authored by the appending
//! Installation's key; `sync` delivers the log's records to an Installation's record-log stream,
//! with a gap-free replay end the first time, as Core delivers them. A put reads the file from
//! the putting Installation's data directory, as the Host does, and blob reads serve those bytes
//! to every Installation. Faults are injected at this capability boundary; the Package's own
//! files and transactions are real.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use cloudless_generated_package_backend::backend;
use cloudless_package_sdk::BackendError;
use cloudless_package_sdk::testing::{Harness, HarnessBuilder, ScriptedCapability};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const IDENTITY: &str = "team.example.reidentified";
pub const LOG: &str = "cloudless.synchronization.immutable-record-log";
pub const BLOBS: &str = "cloudless.synchronization.blobs";
pub const PRINCIPALS: &str = "cloudless.principals";

/// Faults the next calls meet.
#[derive(Default)]
pub struct Faults {
    /// The next append is committed, but its reply is lost (outcome uncertain).
    pub reply_lost: bool,
    /// How many puts fail with a retryable storage error.
    pub failing_puts: u32,
    /// Every put fails with this code, not retryable (until cleared).
    pub put_error: Option<String>,
    /// Every append fails with this code, not retryable (until cleared).
    pub append_error: Option<String>,
    /// Blobs report this state instead of `present` (until cleared).
    pub blob_state: Option<String>,
    /// Opening a record waits for history access (until cleared).
    pub open_waiting: bool,
}

/// The shared Workspace.
#[derive(Default)]
pub struct World {
    pub records: Mutex<Vec<Value>>,
    pub blobs: Mutex<BTreeMap<String, Vec<u8>>>,
    pub faults: Mutex<Faults>,
    /// Signing key → (kind, name).
    pub people: Mutex<BTreeMap<String, (&'static str, Option<String>)>>,
}

fn sha_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl World {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn person(&self, key: &str, name: &str) {
        self.people
            .lock()
            .unwrap()
            .insert(key.to_owned(), ("person", Some(name.to_owned())));
    }

    pub fn agent(&self, key: &str) {
        self.people
            .lock()
            .unwrap()
            .insert(key.to_owned(), ("agent", None));
    }

    pub fn record_count(&self) -> usize {
        self.records.lock().unwrap().len()
    }

    fn append(&self, key: &str, payload: &Value) -> Result<Value, BackendError> {
        let mut faults = self.faults.lock().unwrap();
        if let Some(code) = &faults.append_error {
            return Err(BackendError::new(code, false, json!({})));
        }
        let mut records = self.records.lock().unwrap();
        let n = records.len() + 1;
        let record = json!({
            "kind": "record",
            "cursor": format!("{n:050x}"),
            "recordId": format!("{n:064x}"),
            "orderKey": format!("{n:082x}"),
            "author": key,
            "purpose": payload["purpose"],
            "signature": format!("signature-{n}"),
            "canonical": payload["canonical"],
            "sealedRecord": URL_SAFE_NO_PAD.encode((n as u64).to_be_bytes()),
        });
        records.push(record.clone());
        if faults.reply_lost {
            faults.reply_lost = false;
            return Err(
                BackendError::new("outcome_unknown", true, json!({})).with_outcome_uncertain(true)
            );
        }
        Ok(json!({
            "recordId": record["recordId"],
            "orderKey": record["orderKey"],
            "author": record["author"],
            "signature": record["signature"],
            "sealedRecord": record["sealedRecord"],
            "durability": "committed",
        }))
    }

    fn open(&self, payload: &Value) -> Value {
        if self.faults.lock().unwrap().open_waiting {
            let count = payload["sealedRecords"].as_array().unwrap().len();
            return json!({
                "results": vec![json!({ "status": "waiting_for_history_access" }); count],
            });
        }
        let records = self.records.lock().unwrap();
        let results: Vec<Value> = payload["sealedRecords"]
            .as_array()
            .unwrap()
            .iter()
            .map(|sealed| {
                let bytes = URL_SAFE_NO_PAD.decode(sealed.as_str().unwrap()).unwrap();
                let n = u64::from_be_bytes(bytes.try_into().unwrap()) as usize;
                let r = &records[n - 1];
                json!({
                    "status": "ready",
                    "recordId": r["recordId"],
                    "orderKey": r["orderKey"],
                    "author": r["author"],
                    "purpose": r["purpose"],
                    "signature": r["signature"],
                    "canonical": r["canonical"],
                })
            })
            .collect();
        json!({ "results": results })
    }

    fn put(&self, data: &Path, payload: &Value) -> Result<Value, BackendError> {
        {
            let mut faults = self.faults.lock().unwrap();
            if let Some(code) = &faults.put_error {
                return Err(BackendError::new(code, false, json!({})));
            }
            if faults.failing_puts > 0 {
                faults.failing_puts -= 1;
                return Err(BackendError::new("storage_error", true, json!({})));
            }
        }
        let bytes = std::fs::read(data.join(payload["path"].as_str().unwrap()))
            .map_err(|_| BackendError::new("capability_unavailable", false, json!({})))?;
        let sha = sha_hex(&bytes);
        assert_eq!(payload["sha256"], sha, "the put names the file's own hash");
        assert_eq!(payload["size"], bytes.len() as u64);
        // A blob ID unlike the content hash, so the Package cannot confuse the two.
        let blob_id = sha_hex(format!("blob:{sha}").as_bytes());
        self.blobs.lock().unwrap().insert(blob_id.clone(), bytes);
        Ok(json!({ "blobId": blob_id, "sha256": sha, "size": payload["size"] }))
    }

    fn status(&self, payload: &Value) -> Value {
        let blobs = self.blobs.lock().unwrap();
        let state = self.faults.lock().unwrap().blob_state.clone();
        let statuses: Vec<Value> = payload["blobs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|blob| {
                let present = blobs.contains_key(blob["blobId"].as_str().unwrap());
                let (state, reason) = match (&state, present) {
                    (Some(state), _) => (
                        state.clone(),
                        if state == "waiting_for_key" {
                            "key_missing"
                        } else {
                            "none"
                        },
                    ),
                    (None, true) => ("present".to_owned(), "none"),
                    (None, false) => ("unavailable".to_owned(), "no_peer"),
                };
                json!({ "blob": blob, "state": state, "reason": reason })
            })
            .collect();
        json!({ "blobs": statuses })
    }

    fn read(&self, payload: &Value) -> Result<Value, BackendError> {
        let blobs = self.blobs.lock().unwrap();
        let bytes = blobs
            .get(payload["blob"]["blobId"].as_str().unwrap())
            .ok_or_else(|| BackendError::new("capability_unavailable", false, json!({})))?;
        let offset = payload["offset"].as_u64().unwrap() as usize;
        let max = payload["maxBytes"].as_u64().unwrap() as usize;
        let end = (offset + max).min(bytes.len());
        Ok(json!({ "data": STANDARD.encode(&bytes[offset..end]) }))
    }

    fn principals(&self, method: &str, payload: &Value) -> Result<Value, BackendError> {
        let people = self.people.lock().unwrap();
        match method {
            "current" => Ok(json!({
                "workspaceId": "ab".repeat(16),
                "cursor": "0",
                "principals": people.iter().map(|(key, (kind, name))| json!({
                    "principalId": key,
                    "kind": kind,
                    "stewardPrincipalId": if *kind == "agent" { json!("ee".repeat(32)) } else { Value::Null },
                    "keys": [key],
                    "name": name,
                    "fingerprint": &key[..12],
                })).collect::<Vec<_>>(),
            })),
            "resolve_author" => Ok(json!({
                "authors": payload["identities"].as_array().unwrap().iter().map(|key| {
                    let key = key.as_str().unwrap();
                    match people.get(key) {
                        Some((kind, _)) => json!({"identity": key, "status": "resolved", "principalId": key, "kind": kind}),
                        None => json!({"identity": key, "status": "unknown", "principalId": null, "kind": null}),
                    }
                }).collect::<Vec<_>>(),
            })),
            other => panic!("unexpected principals call {other}"),
        }
    }
}

/// One Installation in the scripted Workspace.
pub struct Node {
    pub harness: Harness,
    pub log: ScriptedCapability,
    pub blobs: ScriptedCapability,
    pub principals: ScriptedCapability,
    pub key: String,
    pub data: PathBuf,
    /// How many of the world's records this node's stream has had.
    pub delivered: usize,
    pub qualified: bool,
}

impl Node {
    /// Starts an Installation with signing key `key` over `data`.
    pub async fn start(world: &Arc<World>, key: &str, data: &Path) -> Self {
        let w = world.clone();
        let author = key.to_owned();
        let log = ScriptedCapability::new().calls(move |method, payload| match method {
            "append" => w.append(&author, &payload),
            "open" => Ok(w.open(&payload)),
            other => panic!("unexpected record-log call {other}"),
        });
        let w = world.clone();
        let directory = data.to_path_buf();
        let blobs = ScriptedCapability::new().calls(move |method, payload| match method {
            "put" => w.put(&directory, &payload),
            "retain" | "release" | "prefer_fetch" => Ok(json!({})),
            "status" => Ok(w.status(&payload)),
            "read" => w.read(&payload),
            other => panic!("unexpected blobs call {other}"),
        });
        let w = world.clone();
        let principals =
            ScriptedCapability::new().calls(move |method, payload| w.principals(method, &payload));
        let mut harness = HarnessBuilder::new(backend())
            .package_identity(IDENTITY)
            .process_minor(1)
            .data_directory(data)
            .installation(key, "Installation")
            .capability_minor(LOG, log.clone(), 1)
            .capability_minor(BLOBS, blobs.clone(), 1)
            .capability_minor(PRINCIPALS, principals.clone(), 1)
            .capability_minor("cloudless.signing", ScriptedCapability::new(), 0)
            .capability_minor("cloudless.workspace-context", ScriptedCapability::new(), 0)
            .start()
            .await;
        harness.activate().await.unwrap();
        log.stream().opened().await;
        Self {
            harness,
            log,
            blobs,
            principals,
            key: key.to_owned(),
            data: data.to_path_buf(),
            delivered: 0,
            qualified: false,
        }
    }

    /// Delivers every record this node has not had, then (the first time) a gap-free replay end.
    pub async fn sync(&mut self, world: &World) {
        let records: Vec<Value> = world.records.lock().unwrap()[self.delivered..].to_vec();
        for record in records {
            assert!(
                self.log.stream().send(record).await,
                "the record stream is open"
            );
            self.delivered += 1;
        }
        if !self.qualified {
            assert!(
                self.log
                    .stream()
                    .send(json!({
                        "kind": "replay_end",
                        "cursor": format!("{:050x}", self.delivered),
                        "gapFree": true,
                    }))
                    .await
            );
            self.qualified = true;
        }
    }

    /// Reports the record log's availability.
    pub async fn availability(&self, availability: &str) {
        assert!(
            self.log
                .stream()
                .send(json!({"kind": "state", "availability": availability, "pendingRecordCount": "0"}))
                .await
        );
    }

    pub async fn request(
        &mut self,
        operation: &str,
        payload: Value,
    ) -> Result<Value, BackendError> {
        self.harness.request(operation, payload).await
    }

    /// The `skillset.get` answer.
    pub async fn get(&mut self, id: &str) -> Value {
        self.request("skillset.get", json!({ "skillSetId": id }))
            .await
            .unwrap()
    }

    /// Polls `skillset.get` until `done` holds, for at most ten seconds.
    pub async fn until(&mut self, id: &str, what: &str, done: impl Fn(&Value) -> bool) -> Value {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            // Not known yet reads as nothing.
            let got = self
                .request("skillset.get", json!({ "skillSetId": id }))
                .await
                .unwrap_or(Value::Null);
            if done(&got) {
                return got;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for {what}: {got:#}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// The calls this node made to the blob store with `method`.
    pub fn blob_calls(&self, method: &str) -> Vec<Value> {
        self.blobs
            .recorded_calls()
            .into_iter()
            .filter(|call| call.method == method)
            .map(|call| call.payload)
            .collect()
    }

    pub fn log_calls(&self, method: &str) -> usize {
        self.log
            .recorded_calls()
            .iter()
            .filter(|call| call.method == method)
            .count()
    }
}

/// A skill set folder: a manifest, a README, a skill, an executable script and a script by
/// extension.
pub fn skill_set_folder(root: &Path, name: &str) {
    std::fs::create_dir_all(root.join("skills/plan/scripts")).unwrap();
    std::fs::write(
        root.join("skillset.json"),
        format!(r#"{{"name":"{name}"}}"#),
    )
    .unwrap();
    std::fs::write(root.join("README.md"), format!("# {name}\n")).unwrap();
    std::fs::write(
        root.join("skills/plan/SKILL.md"),
        "---\nname: plan\ndescription: Plan it.\n---\n",
    )
    .unwrap();
    std::fs::write(
        root.join("skills/plan/scripts/cli.mjs"),
        "console.log(1);\n",
    )
    .unwrap();
    std::fs::write(root.join("install"), "#!/bin/sh\necho hi\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(root.join("install"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
}

/// Creates a private skill set from `folder` and returns its ID.
pub async fn create(node: &mut Node, folder: &Path) -> String {
    node.request(
        "skillset.create",
        json!({ "path": folder.to_string_lossy() }),
    )
    .await
    .unwrap()["skillSetId"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[cfg(unix)]
pub fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o111 != 0
}
