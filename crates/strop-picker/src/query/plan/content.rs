use super::super::facts::RowFacts;
use super::super::parser::{
    BooleanExpr, CaseMode, ContentExpr, QueryDiagnostic, QueryState, SearchQuery,
};
use super::{
    admission::{Admission, Evidence},
    build_regex, case_insensitive,
};

/// The register text and the exact Rust matcher for continuing a project search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContinuingTerm<'a> {
    pub source: &'a str,
    pub pattern: &'a str,
    /// The builder flag, which `Regex::as_str` does not include.
    pub case_insensitive: bool,
}

/// The compiled search expression and its case behavior.
#[derive(Debug, Clone)]
pub struct ContentPlan {
    pub expr: ContentExpr,
    atoms: Atoms,
    /// The original spelling, before literal escaping and whole-word wrapping.
    term_source: Option<String>,
    pub case: CaseMode,
    /// The row decision beyond the expression: the Boolean AST, or the
    /// flat `kind:`/`repo:` filters the file selection cannot apply.
    admission: Option<Admission>,
}

#[derive(Debug, Clone)]
enum Atoms {
    Simple(regex::Regex),
    Boolean {
        positive: Vec<regex::Regex>,
        /// The line provider's union prefilter, not itself an atom (0063 §4).
        provider: String,
    },
}

impl ContentPlan {
    /// The provider pattern (`rg -e`). `-F` only for simple literals.
    pub fn provider_pattern(&self) -> &str {
        match &self.atoms {
            Atoms::Simple(_) => self.expr.source(),
            Atoms::Boolean { provider, .. } => provider,
        }
    }

    pub fn is_literal(&self) -> bool {
        matches!(self.atoms, Atoms::Simple(_)) && matches!(self.expr, ContentExpr::Literal(_))
    }

    /// Smart-case exact admission is per atom. A Boolean provider union must
    /// not become case-sensitive merely because one sibling has uppercase:
    /// folding the prefilter is sound because exact admission remains per atom.
    pub fn provider_case(&self) -> CaseMode {
        if matches!(self.atoms, Atoms::Boolean { .. }) && self.case == CaseMode::Smart {
            CaseMode::Ignore
        } else {
            self.case
        }
    }

    fn atoms(&self) -> &[regex::Regex] {
        match &self.atoms {
            Atoms::Simple(regex) => std::slice::from_ref(regex),
            Atoms::Boolean { positive, .. } => positive,
        }
    }

    /// Hits come from the atoms, not their provider alternation: even a
    /// legitimate match of one atom can hide an overlapping sibling.
    pub fn spans<'a>(&'a self, text: &'a str) -> impl Iterator<Item = regex::Match<'a>> + 'a {
        let atoms = self.atoms();
        let mut seen = (atoms.len() > 1).then(std::collections::HashSet::new);
        atoms
            .iter()
            .flat_map(move |atom| atom.find_iter(text))
            .filter(move |hit| {
                seen.as_mut()
                    .is_none_or(|seen| seen.insert((hit.start(), hit.end())))
            })
    }

    /// Relocate a retained hit on a changed line, not a fresh admission.
    /// Both offsets are zero-based bytes. Duplicates cannot affect the minimum,
    /// so don't build the span iterator's deduplication set for a long line.
    pub fn nearest_positive(&self, line: &str, byte: usize) -> Option<usize> {
        let mut best = None;
        for atom in self.atoms() {
            for hit in atom.find_iter(line) {
                let start = hit.start();
                if start == byte {
                    return Some(start);
                }
                let candidate = (start.abs_diff(byte), start);
                if best.is_none_or(|previous| candidate < previous) {
                    best = Some(candidate);
                }
                // Starts are ordered within this atom, not across siblings.
                if start > byte {
                    break;
                }
            }
        }
        best.map(|(_, start)| start)
    }

    /// The sole positive atom after NOT parity, without deduplicating equal patterns.
    pub fn single_target(&self) -> Option<&regex::Regex> {
        match self.atoms() {
            [atom] => Some(atom),
            _ => None,
        }
    }

    pub fn replacement_target(&self) -> ReplacementTarget {
        match self.single_target() {
            Some(atom) => ReplacementTarget::Single(atom.clone()),
            None if self.atoms().is_empty() => ReplacementTarget::Missing,
            None => ReplacementTarget::Ambiguous(self.atoms().len()),
        }
    }

    /// The same target as replacement, including its per-atom smart case.
    pub fn continuing_term(&self) -> Option<ContinuingTerm<'_>> {
        let pattern = self.single_target()?.as_str();
        Some(ContinuingTerm {
            source: self.term_source.as_deref()?,
            pattern,
            case_insensitive: case_insensitive(pattern, self.case),
        })
    }

    /// Compile the content expression. A content surface REQUIRES an
    /// expression (0051 §3: a filter-only grep explains itself instead
    /// of searching every byte).
    pub fn compile(query: &SearchQuery) -> Result<Option<Self>, QueryDiagnostic> {
        let case = query.case_mode();
        if let Some(boolean) = &query.boolean {
            if query.state != QueryState::Ready {
                return Err(query.diagnostics.first().cloned().unwrap_or_else(|| {
                    QueryDiagnostic {
                        range: 0..query.source.len(),
                        message: "incomplete query".into(),
                        suggestion: None,
                    }
                }));
            }
            let exact = Admission::compile_expr(boolean, case, query.content_range())?;
            let positive = exact.positive_atoms();
            let mut pattern = String::new();
            for atom in &positive {
                if !pattern.is_empty() {
                    pattern.push('|');
                }
                pattern.push_str("(?:");
                pattern.push_str(atom.as_str());
                pattern.push(')');
            }
            if positive.is_empty() {
                // Line-only surfaces can admit rows without a content hit.
                pattern.push_str("()");
            }
            return Ok(Some(ContentPlan {
                expr: ContentExpr::Regex(boolean.to_query_string()),
                term_source: query.first_positive_source().map(str::to_owned),
                atoms: Atoms::Boolean {
                    positive,
                    provider: pattern,
                },
                case,
                admission: Some(exact),
            }));
        }
        let Some(expr) = &query.content else {
            return Ok(None);
        };
        let regex = Self::compile_expression(expr, case).map_err(|mut diagnostic| {
            diagnostic.range = query.content_range();
            diagnostic
        })?;
        // The file selection already applies the path family; only the
        // filters it cannot judge make a per-line decision.
        let admission = if query.kinds.is_empty()
            && query.exclude_kinds.is_empty()
            && query.repos.is_empty()
            && query.exclude_repos.is_empty()
        {
            None
        } else {
            Admission::compile(query)?
        };
        Ok(Some(ContentPlan {
            expr: expr.clone(),
            atoms: Atoms::Simple(regex),
            term_source: query.first_positive_source().map(str::to_owned),
            case,
            admission,
        }))
    }

    /// Exact admission of one name on a surface with no other facts
    /// (a folder's entries): the name is both the text and the path.
    pub fn matches_line(&self, line: &str) -> bool {
        let row = RowFacts {
            path: Some(line),
            text: line,
            ..RowFacts::default()
        };
        self.admits(&row, &Evidence::default())
    }

    /// Exact admission of one line with its path and line number.
    pub fn admits(&self, row: &RowFacts<'_>, evidence: &Evidence<'_>) -> bool {
        let matches = match &self.atoms {
            Atoms::Simple(regex) => regex.is_match(row.text),
            Atoms::Boolean { .. } => true, // The admission tree already tests the atoms.
        };
        matches
            && self
                .admission
                .as_ref()
                .is_none_or(|admission| admission.admits(row, evidence))
    }

    /// Whether building the syntax-fallback symbol index pays off for
    /// this query — only `kind:` atoms consult it (0063 §2).
    pub fn needs_symbols(&self) -> bool {
        self.admission.as_ref().is_some_and(Admission::uses_kind)
    }

    /// Whether discovering project boundaries pays off for this query —
    /// only `repo:` atoms consult the catalog (0063 §2).
    pub fn needs_catalog(&self) -> bool {
        self.admission.as_ref().is_some_and(Admission::uses_repo)
    }

    pub fn compile_expression(
        expr: &ContentExpr,
        case: CaseMode,
    ) -> Result<regex::Regex, QueryDiagnostic> {
        match expr {
            ContentExpr::Literal(text) => build_regex(&regex::escape(text), case),
            ContentExpr::Regex(pattern) => build_regex(pattern, case),
        }
    }
}

/// What a With/Review flow may replace (0063 §4): the single
/// identifiable positive target. Negative terms and metadata constrain
/// admission but are never targets; more than one positive atom is an
/// explicit ambiguity, not a silent first-match.
#[derive(Debug, Clone)]
pub enum ReplacementTarget {
    /// Exactly one positive content atom, compiled with the query's
    /// case behavior.
    Single(regex::Regex),
    /// N positive content atoms: a valid search, an ambiguous replace.
    Ambiguous(usize),
    /// No positive content atom: nothing identifiable to replace.
    Missing,
}

impl ContentExpr {
    fn source(&self) -> &str {
        match self {
            Self::Literal(text) | Self::Regex(text) => text,
        }
    }
}

impl SearchQuery {
    pub(in crate::query) fn first_positive_source(&self) -> Option<&str> {
        self.whole_word_source
            .as_deref()
            .or_else(|| match &self.boolean {
                Some(expr) => first_positive_atom(expr, false),
                None => self.content.as_ref().map(ContentExpr::source),
            })
    }

    /// Whether the query names something to look for: free text, a
    /// `text:`/`regex:`, or a content atom outside any `NOT`. Filters
    /// alone select files; they are not a search.
    pub fn has_positive_content(&self) -> bool {
        self.first_positive_source().is_some()
    }

    /// The `workspace/symbol` wire probe (0063 §4): only bare content
    /// text crosses — the positive content atoms' literal text joined
    /// by spaces, or empty when the query has none. Qualifiers,
    /// operators and regex patterns never reach the LSP wire; returned
    /// candidates are filtered locally against the full AST. `None`
    /// when the query is not Ready — a broken query asks nothing.
    pub fn wsymbols_probe(&self) -> Option<String> {
        if self.state != QueryState::Ready {
            return None;
        }
        Some(match &self.boolean {
            Some(expr) => {
                let mut atoms = Vec::new();
                positive_literal_atoms(expr, false, &mut atoms);
                atoms.join(" ")
            }
            None => match &self.content {
                Some(ContentExpr::Literal(text)) => text.clone(),
                Some(ContentExpr::Regex(_)) | None => String::new(),
            },
        })
    }
}

fn first_positive_atom(expr: &BooleanExpr, negated: bool) -> Option<&str> {
    match expr {
        BooleanExpr::And(operands) | BooleanExpr::Or(operands) => operands
            .iter()
            .find_map(|operand| first_positive_atom(operand, negated)),
        BooleanExpr::Not(inner) => first_positive_atom(inner, !negated),
        BooleanExpr::Content(atom) => (!negated).then_some(atom.text.as_str()),
        BooleanExpr::Metadata(_) => None,
    }
}

/// Positive non-regex content atoms by NOT-parity, in tree order:
/// `NOT NOT x` is x again; regex patterns stay local.
fn positive_literal_atoms(expr: &BooleanExpr, negated: bool, out: &mut Vec<String>) {
    match expr {
        BooleanExpr::And(operands) | BooleanExpr::Or(operands) => {
            for operand in operands {
                positive_literal_atoms(operand, negated, out);
            }
        }
        BooleanExpr::Not(inner) => positive_literal_atoms(inner, !negated, out),
        BooleanExpr::Content(atom) => {
            if !negated && !atom.regex {
                out.push(atom.text.clone());
            }
        }
        BooleanExpr::Metadata(_) => {}
    }
}
