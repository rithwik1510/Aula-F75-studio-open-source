use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const PROFILE_SCHEMA_VERSION: u32 = 2;
pub const MAX_PROFILES: usize = 50;
pub const MAX_PROFILE_NAME_CHARS: usize = 60;
pub const MAX_PER_KEY_COLORS: usize = 12;
pub const F75_CONTROL_COUNT: usize = 81;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileKeyColor {
    pub led_index: u8,
    pub color: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "effect", rename_all = "camelCase")]
pub enum ProfileScene {
    Solid {
        color: String,
        brightness: u8,
    },
    Breathe {
        color: String,
        brightness: u8,
        speed: f32,
    },
    Wave {
        color: String,
        brightness: u8,
        speed: f32,
    },
    PerKey {
        brightness: u8,
        keys: Vec<ProfileKeyColor>,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LightingProfile {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    pub scene: ProfileScene,
    #[serde(default)]
    pub power_policy: Option<ProfilePowerPolicy>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProfileDraft {
    pub id: Option<String>,
    pub name: String,
    pub scene: ProfileScene,
    #[serde(default)]
    pub power_policy: Option<ProfilePowerPolicy>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilePowerPolicy {
    pub auto_stop_enabled: bool,
    pub idle_stop_minutes: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoreFile {
    schema_version: u32,
    profiles: Vec<LightingProfile>,
}

impl Default for StoreFile {
    fn default() -> Self {
        Self {
            schema_version: PROFILE_SCHEMA_VERSION,
            profiles: Vec::new(),
        }
    }
}

#[derive(Debug)]
pub enum ProfileError {
    Io(String),
    Invalid(String),
    Corrupt(String),
    NotFound(String),
    LimitReached,
}

impl fmt::Display for ProfileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "profile storage failed: {error}"),
            Self::Invalid(error) => write!(formatter, "invalid profile: {error}"),
            Self::Corrupt(error) => write!(formatter, "profile store is corrupt: {error}"),
            Self::NotFound(id) => write!(formatter, "profile {id} was not found"),
            Self::LimitReached => write!(
                formatter,
                "profile limit reached; delete one of the {MAX_PROFILES} profiles first"
            ),
        }
    }
}

impl std::error::Error for ProfileError {}

pub struct ProfileStore {
    directory: PathBuf,
}

impl ProfileStore {
    pub fn at(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    pub fn list(&self) -> Result<Vec<LightingProfile>, ProfileError> {
        Ok(self.load()?.profiles)
    }

    pub fn save(&self, draft: ProfileDraft) -> Result<LightingProfile, ProfileError> {
        validate_name(&draft.name)?;
        validate_scene(&draft.scene)?;
        validate_power_policy(draft.power_policy)?;

        let mut store = self.load()?;
        let now = utc_now();
        let trimmed_name = draft.name.trim().to_owned();

        let profile = if let Some(id) = draft.id {
            let existing = store
                .profiles
                .iter_mut()
                .find(|profile| profile.id == id)
                .ok_or_else(|| ProfileError::NotFound(id.clone()))?;
            existing.name = trimmed_name;
            existing.updated_at = now;
            existing.scene = draft.scene;
            existing.power_policy = draft.power_policy;
            existing.clone()
        } else {
            if store.profiles.len() >= MAX_PROFILES {
                return Err(ProfileError::LimitReached);
            }
            let profile = LightingProfile {
                schema_version: PROFILE_SCHEMA_VERSION,
                id: Uuid::new_v4().to_string(),
                name: trimmed_name,
                created_at: now.clone(),
                updated_at: now,
                scene: draft.scene,
                power_policy: draft.power_policy,
            };
            store.profiles.insert(0, profile.clone());
            profile
        };

        self.persist(&store)?;
        Ok(profile)
    }

    pub fn delete(&self, id: &str) -> Result<(), ProfileError> {
        let mut store = self.load()?;
        let original_len = store.profiles.len();
        store.profiles.retain(|profile| profile.id != id);
        if store.profiles.len() == original_len {
            return Err(ProfileError::NotFound(id.to_owned()));
        }
        self.persist(&store)
    }

    pub fn reorder(&self, ordered_ids: &[String]) -> Result<(), ProfileError> {
        let mut store = self.load()?;
        if ordered_ids.len() != store.profiles.len() {
            return Err(ProfileError::Invalid(
                "profile order must include every saved profile exactly once".to_owned(),
            ));
        }

        let mut profiles: std::collections::HashMap<String, LightingProfile> =
            std::collections::HashMap::from_iter(
                store
                    .profiles
                    .drain(..)
                    .map(|profile| (profile.id.clone(), profile)),
            );
        let mut reordered = Vec::with_capacity(ordered_ids.len());
        for id in ordered_ids {
            let profile = profiles.remove(id).ok_or_else(|| {
                ProfileError::Invalid(format!("unknown or repeated profile {id}"))
            })?;
            reordered.push(profile);
        }
        if !profiles.is_empty() {
            return Err(ProfileError::Invalid(
                "profile order omitted one or more saved profiles".to_owned(),
            ));
        }

        store.profiles = reordered;
        self.persist(&store)
    }

    pub fn export_json(&self, id: &str) -> Result<String, ProfileError> {
        let profile = self
            .load()?
            .profiles
            .into_iter()
            .find(|profile| profile.id == id)
            .ok_or_else(|| ProfileError::NotFound(id.to_owned()))?;
        serde_json::to_string_pretty(&profile).map_err(|error| ProfileError::Io(error.to_string()))
    }

    pub fn import_json(&self, json: &str) -> Result<LightingProfile, ProfileError> {
        let imported: LightingProfile = serde_json::from_str(json)
            .map_err(|error| ProfileError::Invalid(format!("invalid JSON: {error}")))?;
        if !matches!(imported.schema_version, 1 | PROFILE_SCHEMA_VERSION) {
            return Err(ProfileError::Invalid(format!(
                "unsupported schema version {}",
                imported.schema_version
            )));
        }

        self.save(ProfileDraft {
            id: None,
            name: imported.name,
            scene: imported.scene,
            power_policy: imported.power_policy,
        })
    }

    fn load(&self) -> Result<StoreFile, ProfileError> {
        let primary = self.store_path();
        if !primary.exists() {
            return Ok(StoreFile::default());
        }

        match read_store(&primary) {
            Ok(store) => Ok(store),
            Err(primary_error) => {
                let backup = self.backup_path();
                if !backup.exists() {
                    return Err(ProfileError::Corrupt(primary_error));
                }
                read_store(&backup).map_err(|backup_error| {
                    ProfileError::Corrupt(format!(
                        "primary: {primary_error}; backup: {backup_error}"
                    ))
                })
            }
        }
    }

    fn persist(&self, store: &StoreFile) -> Result<(), ProfileError> {
        fs::create_dir_all(&self.directory).map_err(|error| ProfileError::Io(error.to_string()))?;
        let primary = self.store_path();
        if primary.exists() {
            fs::copy(&primary, self.backup_path())
                .map_err(|error| ProfileError::Io(error.to_string()))?;
        }

        let json = serde_json::to_vec_pretty(store)
            .map_err(|error| ProfileError::Io(error.to_string()))?;
        let temporary = self.directory.join("profiles.next.json");
        fs::write(&temporary, json).map_err(|error| ProfileError::Io(error.to_string()))?;
        fs::rename(&temporary, &primary).map_err(|error| ProfileError::Io(error.to_string()))
    }

    fn store_path(&self) -> PathBuf {
        self.directory.join("profiles.json")
    }

    fn backup_path(&self) -> PathBuf {
        self.directory.join("profiles.backup.json")
    }
}

fn read_store(path: &Path) -> Result<StoreFile, String> {
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    let mut store: StoreFile = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if !matches!(store.schema_version, 1 | PROFILE_SCHEMA_VERSION) {
        return Err(format!(
            "unsupported schema version {}",
            store.schema_version
        ));
    }
    for profile in &mut store.profiles {
        if !matches!(profile.schema_version, 1 | PROFILE_SCHEMA_VERSION) {
            return Err(format!(
                "profile {} uses unsupported schema version {}",
                profile.id, profile.schema_version
            ));
        }
        validate_name(&profile.name).map_err(|error| error.to_string())?;
        validate_scene(&profile.scene).map_err(|error| error.to_string())?;
        validate_power_policy(profile.power_policy).map_err(|error| error.to_string())?;
        profile.schema_version = PROFILE_SCHEMA_VERSION;
    }
    store.schema_version = PROFILE_SCHEMA_VERSION;
    Ok(store)
}

fn validate_name(name: &str) -> Result<(), ProfileError> {
    let trimmed = name.trim();
    let length = trimmed.chars().count();
    if length == 0 {
        return Err(ProfileError::Invalid("name cannot be empty".to_owned()));
    }
    if length > MAX_PROFILE_NAME_CHARS {
        return Err(ProfileError::Invalid(format!(
            "name cannot exceed {MAX_PROFILE_NAME_CHARS} characters"
        )));
    }
    Ok(())
}

fn validate_scene(scene: &ProfileScene) -> Result<(), ProfileError> {
    let (brightness, speed) = match scene {
        ProfileScene::Solid { color, brightness } => {
            validate_color(color)?;
            (*brightness, None)
        }
        ProfileScene::Breathe {
            color,
            brightness,
            speed,
        }
        | ProfileScene::Wave {
            color,
            brightness,
            speed,
        } => {
            validate_color(color)?;
            (*brightness, Some(*speed))
        }
        ProfileScene::PerKey { brightness, keys } => {
            if keys.len() != F75_CONTROL_COUNT {
                return Err(ProfileError::Invalid(format!(
                    "per-key scene must contain {F75_CONTROL_COUNT} controls"
                )));
            }
            let mut indices = std::collections::BTreeSet::new();
            let mut colors = std::collections::BTreeSet::new();
            for key in keys {
                if !indices.insert(key.led_index) {
                    return Err(ProfileError::Invalid(format!(
                        "LED index {} appears more than once",
                        key.led_index
                    )));
                }
                validate_color(&key.color)?;
                colors.insert(&key.color);
            }
            if colors.len() > MAX_PER_KEY_COLORS {
                return Err(ProfileError::Invalid(format!(
                    "per-key scene exceeds {MAX_PER_KEY_COLORS} color groups"
                )));
            }
            (*brightness, None)
        }
    };

    if !(5..=100).contains(&brightness) {
        return Err(ProfileError::Invalid(
            "brightness must be between 5 and 100".to_owned(),
        ));
    }
    if let Some(speed) = speed
        && !(0.5..=2.0).contains(&speed)
    {
        return Err(ProfileError::Invalid(
            "speed must be between 0.5 and 2.0".to_owned(),
        ));
    }
    Ok(())
}

fn validate_color(color: &str) -> Result<(), ProfileError> {
    if color.len() != 7
        || !color.starts_with('#')
        || !color[1..]
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return Err(ProfileError::Invalid(format!(
            "{color:?} is not a #RRGGBB color"
        )));
    }
    Ok(())
}

fn validate_power_policy(policy: Option<ProfilePowerPolicy>) -> Result<(), ProfileError> {
    if let Some(policy) = policy
        && !(1..=120).contains(&policy.idle_stop_minutes)
    {
        return Err(ProfileError::Invalid(
            "battery guard idle time must be between 1 and 120 minutes".to_owned(),
        ));
    }
    Ok(())
}

fn utc_now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn solid_draft(name: &str) -> ProfileDraft {
        ProfileDraft {
            id: None,
            name: name.to_owned(),
            scene: ProfileScene::Solid {
                color: "#FF6B3D".to_owned(),
                brightness: 82,
            },
            power_policy: Some(ProfilePowerPolicy {
                auto_stop_enabled: true,
                idle_stop_minutes: 20,
            }),
        }
    }

    #[test]
    fn saves_updates_lists_and_deletes_profiles() {
        let directory = tempdir().unwrap();
        let store = ProfileStore::at(directory.path());
        let created = store.save(solid_draft("Desk")).unwrap();

        assert_eq!(store.list().unwrap(), vec![created.clone()]);

        let updated = store
            .save(ProfileDraft {
                id: Some(created.id.clone()),
                name: "Evening".to_owned(),
                scene: created.scene,
                power_policy: created.power_policy,
            })
            .unwrap();
        assert_eq!(updated.name, "Evening");

        store.delete(&created.id).unwrap();
        assert!(store.list().unwrap().is_empty());
    }

    #[test]
    fn reorders_only_with_a_complete_unique_id_list() {
        let directory = tempdir().unwrap();
        let store = ProfileStore::at(directory.path());
        let first = store.save(solid_draft("First")).unwrap();
        let second = store.save(solid_draft("Second")).unwrap();

        store
            .reorder(&[first.id.clone(), second.id.clone()])
            .unwrap();
        assert_eq!(
            store
                .list()
                .unwrap()
                .into_iter()
                .map(|profile| profile.name)
                .collect::<Vec<_>>(),
            vec!["First", "Second"]
        );
        assert!(
            store
                .reorder(&[first.id.clone(), first.id.clone()])
                .is_err()
        );
    }

    #[test]
    fn exported_profile_can_be_imported_with_a_new_identity() {
        let directory = tempdir().unwrap();
        let store = ProfileStore::at(directory.path());
        let created = store.save(solid_draft("Desk")).unwrap();
        let json = store.export_json(&created.id).unwrap();
        let imported = store.import_json(&json).unwrap();

        assert_ne!(created.id, imported.id);
        assert_eq!(created.name, imported.name);
        assert_eq!(store.list().unwrap().len(), 2);
    }

    #[test]
    fn corrupt_primary_recovers_from_last_known_good_backup() {
        let directory = tempdir().unwrap();
        let store = ProfileStore::at(directory.path());
        let first = store.save(solid_draft("First")).unwrap();
        store.save(solid_draft("Second")).unwrap();
        fs::write(store.store_path(), b"not-json").unwrap();

        let recovered = store.list().unwrap();
        assert_eq!(recovered, vec![first]);
    }

    #[test]
    fn rejects_invalid_names_colors_and_brightness() {
        let directory = tempdir().unwrap();
        let store = ProfileStore::at(directory.path());
        assert!(store.save(solid_draft("   ")).is_err());
        assert!(
            store
                .save(ProfileDraft {
                    id: None,
                    name: "Bad".to_owned(),
                    scene: ProfileScene::Solid {
                        color: "orange".to_owned(),
                        brightness: 101,
                    },
                    power_policy: None,
                })
                .is_err()
        );
    }

    #[test]
    fn migrates_v1_profiles_without_inventing_power_settings() {
        let directory = tempdir().unwrap();
        let store = ProfileStore::at(directory.path());
        fs::create_dir_all(directory.path()).unwrap();
        fs::write(
            store.store_path(),
            r##"{
              "schemaVersion": 1,
              "profiles": [{
                "schemaVersion": 1,
                "id": "legacy",
                "name": "Legacy",
                "createdAt": "2026-01-01T00:00:00.000Z",
                "updatedAt": "2026-01-01T00:00:00.000Z",
                "scene": {"effect":"solid","color":"#FF6B3D","brightness":82}
              }]
            }"##,
        )
        .unwrap();

        let profiles = store.list().unwrap();
        assert_eq!(profiles[0].schema_version, PROFILE_SCHEMA_VERSION);
        assert_eq!(profiles[0].power_policy, None);
    }
}
