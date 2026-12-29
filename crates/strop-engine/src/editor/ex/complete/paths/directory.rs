//! Directory operands share the existing completion ticket and prompt reducer.
use super::*;
use strop_core::workspace::{Filesystem, ResourceLocation};
const CANDIDATE_LIMIT: usize = 1024;

pub(super) fn classify(
    operand: &str,
    context: ResourceLocation,
) -> Result<RemoteCompletionQuery, String> {
    let (directory, segment) = if operand.is_empty() || operand.ends_with('/') {
        (operand, "")
    } else {
        operand
            .rfind('/')
            .map_or(("", operand), |at| (&operand[..=at], &operand[at + 1..]))
    };
    let target = Editor::directory_operand_from(context, directory)?;
    let location = target
        .resource_location()
        .ok_or("completion requires a filesystem namespace")?;
    let bytes = if operand.starts_with("file://") {
        lenient_percent_decode(segment)
    } else {
        segment.as_bytes().to_vec()
    };
    if let Filesystem::Remote(endpoint) = &location.filesystem {
        let file = RemoteFile::from_path(
            endpoint.clone(),
            location.path.join(
                strop_core::workspace::addr::uri::bytes_to_path(bytes)
                    .map_err(|error| error.to_string())?,
            ),
        )
        .map_err(|error| error.to_string())?;
        let mut uri = file.to_string();
        if segment.is_empty() && !uri.ends_with('/') {
            uri.push('/');
        }
        return classify_remote_operand(
            uri.strip_prefix("ssh://")
                .ok_or("invalid remote completion identity")?,
        );
    }
    let plain = !operand.starts_with(['/', '~']) && !operand.contains("://");
    Ok(RemoteCompletionQuery::Directory {
        location,
        segment: bytes,
        typed: plain.then(|| directory.to_owned()),
    })
}

/// The filesystems captured at one prompt moment.
pub(super) struct Sources<'a> {
    pub client: &'a RemoteClient,
    pub local: &'a crate::editor::namespace::LocalFs,
}

/// A name that can be spelled into the prompt as it is: valid text with
/// nothing the ex line would split or a URI would escape.
fn plain_name(name: &std::path::Path) -> Option<&str> {
    name.to_str()
        .filter(|name| !name.contains(|c: char| c.is_whitespace() || c.is_control() || c == '%'))
}

pub(super) fn run(
    typed: Option<&str>,
    location: ResourceLocation,
    segment: &[u8],
    sources: Sources<'_>,
    cancel: &worker::CancelToken,
) -> Outcome<RemoteCompletionResult> {
    let listed =
        match crate::editor::namespace::list(sources.local, &location, sources.client, cancel) {
            Ok(listed) => listed,
            Err(error)
                if error.kind == strop_core::workspace::operation::FsFailureKind::Cancelled =>
            {
                return Outcome::Cancelled(CancelReason::OwnerClosed)
            }
            Err(error) => return Outcome::failed(FailureKind::Io, error.to_string()),
        };
    let mut items = Vec::new();
    let mut limited = !listed.directory.snapshot.state.is_complete();
    for entry in listed.directory.snapshot.entries.iter() {
        if cancel.is_cancelled() {
            return Outcome::Cancelled(CancelReason::OwnerClosed);
        }
        if !strop_core::workspace::addr::uri::path_bytes(entry.name.as_path()).starts_with(segment)
        {
            continue;
        }
        if items.len() == CANDIDATE_LIMIT {
            limited = true;
            break;
        }
        let directory = entry.observation.kind == strop_core::workspace::EntryKind::Directory;
        // A relative operand completes relatively; a name that cannot be
        // typed plainly keeps the lossless URI.
        let relative = typed
            .zip(plain_name(entry.name.as_path()))
            .map(|(directory, name)| format!("{directory}{name}"));
        let mut uri = match relative {
            Some(relative) => relative,
            None => match listed.directory.snapshot.location_of(entry).uri() {
                Ok(uri) => uri,
                Err(error) => return Outcome::failed(FailureKind::Protocol, error.to_string()),
            },
        };
        if directory && !uri.ends_with('/') {
            uri.push('/');
        }
        items.push(RemoteCandidate { uri, directory });
    }
    Outcome::Success(RemoteCompletionResult::Candidates {
        items,
        source: CandidateSource::Directory,
        notes: if limited {
            vec!["limited directory snapshot; refine the path prefix".into()]
        } else {
            Vec::new()
        },
        listed_directory: None,
    })
}
