use super::*;
use strop_core::worker;
use strop_core::workspace::operation::*;
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Compiled {
    pub intents: Vec<OperationIntent>,
    pub sources: Vec<LocatedObservation>,
    pub targets: Vec<(u64, ResourceLocation)>,
}
impl Draft {
    pub(crate) fn compile(
        &self,
        text: &ropey::Rope,
        token: &worker::CancelToken,
    ) -> Result<Compiled, String> {
        if !self.editable() {
            return Err("filename draft is waiting for its admitted operation".into());
        }
        if let Some(error) = &self.geometry.error {
            return Err(error.clone());
        }
        if text.len_bytes() > TEXT_LIMIT || text.len_lines() != self.geometry.rows.len() {
            return Err("filename draft exceeds its projection bounds or lost row identity".into());
        }
        let mut compilation = Compilation {
            result: Compiled {
                intents: Vec::new(),
                sources: Vec::new(),
                targets: Vec::new(),
            },
            represented: vec![0_u8; self.base.len()],
            destinations: HashMap::new(),
        };
        for (line, row) in self.geometry.rows.iter().enumerate() {
            if token.is_cancelled() {
                return Err("filename compilation cancelled".into());
            }
            let slice = text.line(line);
            let text = slice
                .as_str()
                .map(std::borrow::Cow::Borrowed)
                .unwrap_or_else(|| std::borrow::Cow::Owned(slice.to_string()));
            let name = text.strip_suffix('\n').unwrap_or(&text);
            self.compile_row(&mut compilation, line, row, name)?;
        }
        let Compilation {
            mut result,
            represented,
            ..
        } = compilation;
        self.compile_removals(&mut result, &represented)?;
        if result.intents.len() > ROW_LIMIT {
            return Err("filename proposal exceeds the 512-operation bound".into());
        }
        Ok(result)
    }

    fn compile_row(
        &self,
        compilation: &mut Compilation,
        line: usize,
        row: &Row,
        name: &str,
    ) -> Result<(), String> {
        if name.is_empty() {
            if row.origin.is_some() {
                return Err(format!(
                    "draft line {}: an existing entry needs a name; delete the whole line to stage removal",
                    line + 1
                ));
            }
            return Ok(());
        }
        let (destination, directory) = self
            .destination(name)
            .map_err(|error| format!("draft line {}: {error}", line + 1))?;
        if let Some(previous) = compilation.destinations.insert(destination.clone(), line) {
            return Err(format!(
                "draft lines {} and {} name one destination",
                previous + 1,
                line + 1
            ));
        }
        compilation
            .result
            .targets
            .push((row.id, destination.clone()));
        match &row.origin {
            None => {
                let kind = if directory {
                    OperationKind::CreateDirectory
                } else {
                    OperationKind::CreateFile
                };
                compilation
                    .result
                    .intents
                    .push(intent(kind, None, Some(destination)));
            }
            Some(Origin::Original(index)) => {
                let source = self
                    .base
                    .get(*index)
                    .ok_or("filename source token is invalid")?;
                compilation.claim(*index, line)?;
                if directory
                    && source.observation.kind != strop_core::workspace::EntryKind::Directory
                {
                    return Err(format!(
                        "draft line {} cannot change an existing entry's type",
                        line + 1
                    ));
                }
                if matches!(self.row_change(line, name), RowChange::Renamed(_)) {
                    supported(source, line)?;
                    compilation.apply_to(OperationKind::Rename, source, destination);
                }
            }
            Some(Origin::Copy(source)) => {
                if source.observation.kind != strop_core::workspace::EntryKind::File || directory {
                    return Err(format!(
                        "draft line {}: copying directories or changing source type is unsupported",
                        line + 1
                    ));
                }
                if source.location.filesystem != self.root.filesystem {
                    return Err("cross-namespace draft copies are unsupported".into());
                }
                compilation.apply_to(OperationKind::Copy, source, destination);
            }
        }
        Ok(())
    }

    /// Entries no row represents any more are removed.
    fn compile_removals(&self, result: &mut Compiled, represented: &[u8]) -> Result<(), String> {
        for (index, source) in self.base.iter().enumerate() {
            if represented[index] != 0 {
                continue;
            }
            supported(source, index)?;
            // A local delete goes to the Trash; a remote folder has none,
            // so its delete is permanent and the confirm says so.
            let kind = if self.root.filesystem == strop_core::workspace::Filesystem::Local {
                OperationKind::Trash
            } else {
                OperationKind::Remove
            };
            result
                .intents
                .push(intent(kind, Some(source.location.clone()), None));
            condition(&mut result.sources, source);
        }
        Ok(())
    }
}

/// The plan being built and what its rows have claimed so far.
struct Compilation {
    result: Compiled,
    represented: Vec<u8>,
    destinations: HashMap<ResourceLocation, usize>,
}

impl Compilation {
    /// One row, and only one, may stand for an original entry.
    fn claim(&mut self, index: usize, line: usize) -> Result<(), String> {
        self.represented[index] = self.represented[index]
            .checked_add(1)
            .ok_or("filename source use count overflow")?;
        if self.represented[index] != 1 {
            return Err(format!(
                "draft line {} duplicates an original entry identity",
                line + 1
            ));
        }
        Ok(())
    }

    fn apply_to(
        &mut self,
        kind: OperationKind,
        source: &FileReference,
        destination: ResourceLocation,
    ) {
        self.result.intents.push(intent(
            kind,
            Some(source.location.clone()),
            Some(destination),
        ));
        condition(&mut self.result.sources, source);
    }
}

fn intent(
    kind: OperationKind,
    source: Option<ResourceLocation>,
    destination: Option<ResourceLocation>,
) -> OperationIntent {
    OperationIntent {
        kind,
        source,
        destination,
        copy_version: CopyVersion::Stored,
        expected_content: None,
        store: None,
    }
}

fn condition(conditions: &mut Vec<LocatedObservation>, source: &FileReference) {
    if !conditions
        .iter()
        .any(|condition| condition.location == source.location)
    {
        conditions.push(LocatedObservation {
            location: source.location.clone(),
            value: Some(source.observation.clone()),
        });
    }
}
fn supported(source: &FileReference, line: usize) -> Result<(), String> {
    if matches!(
        source.observation.kind,
        strop_core::workspace::EntryKind::File | strop_core::workspace::EntryKind::Directory
    ) {
        Ok(())
    } else {
        Err(format!(
            "draft line {}: link and special-file mutations are unsupported",
            line + 1
        ))
    }
}

pub(crate) fn matches_observed(expected: &Observation, observed: &Observation) -> bool {
    fn known<T: PartialEq>(expected: &Option<T>, observed: &Option<T>) -> bool {
        expected
            .as_ref()
            .is_none_or(|expected| observed.as_ref() == Some(expected))
    }
    expected.kind == observed.kind
        && known(&expected.identity, &observed.identity)
        && known(&expected.size, &observed.size)
        && known(&expected.modified, &observed.modified)
        && known(&expected.changed, &observed.changed)
        && known(&expected.permissions, &observed.permissions)
        && known(&expected.uid, &observed.uid)
        && known(&expected.gid, &observed.gid)
        && known(&expected.links, &observed.links)
        && known(&expected.digest, &observed.digest)
}
