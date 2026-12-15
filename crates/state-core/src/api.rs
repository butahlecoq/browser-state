//! Read envelopes, honest budgets, and opaque cursors.
//!
//! Every read says what state it observed, how complete that observation was,
//! whether it is fresh, why it stopped, and how to continue. A budget applies
//! to whole records; identifiers and incompleteness markers are never trimmed.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::coverage::{Coverage, Freshness, ScopeId};
use crate::ids::{ObservationId, StateId};
use crate::projection::{Entity, EntityId, ObservationForm, Projection, RegionId};
use crate::query::{Predicate, QueryResult, query};

/// Estimated cost of the mandatory envelope, in approximate tokens.
pub const ENVELOPE_MIN_TOKENS: u64 = 24;

/// A cursor whose meaning is owned by [`ReadRegistry`].
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Cursor(String);

impl Cursor {
    /// The opaque token to return to a client.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Cursor({:?})", self.0)
    }
}

/// The facts a cursor is bound to.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ReadBinding {
    /// Pinned state.
    pub state_id: StateId,
    /// Requested scope.
    pub scope: ScopeId,
    /// Projection algorithm version.
    pub projection: String,
    /// Canonical query description, or `none` for an expand/view.
    pub query: String,
    /// Ordering fingerprint of the result set.
    pub order: String,
}

/// A bounded set of live cursors.
///
/// Expiry is explicit: resetting page bindings expires every cursor, and the
/// oldest cursor is evicted when the capacity is reached. A client never
/// continues from the latest state silently.
#[derive(Clone, Debug)]
pub struct ReadRegistry {
    next: u64,
    max_cursors: usize,
    cursors: BTreeMap<String, CursorEntry>,
}

#[derive(Clone, Debug)]
struct CursorEntry {
    binding: ReadBinding,
    offset: usize,
}

impl ReadRegistry {
    /// Creates a registry with a bounded number of live cursors.
    #[must_use]
    pub fn new(max_cursors: usize) -> Self {
        Self {
            next: 1,
            max_cursors: max_cursors.max(1),
            cursors: BTreeMap::new(),
        }
    }

    /// Mints a cursor for the next offset. Exhaustion fails without recycling a token.
    pub fn mint(&mut self, binding: ReadBinding, offset: usize) -> Result<Cursor, ReadError> {
        let token = format!("cur-{:016x}", self.next);
        self.next = self
            .next
            .checked_add(1)
            .ok_or_else(|| ReadError::ReadExpired {
                scope: binding.scope.clone(),
            })?;
        if self.cursors.len() == self.max_cursors {
            self.cursors.pop_first();
        }
        self.cursors
            .insert(token.clone(), CursorEntry { binding, offset });
        Ok(Cursor(token))
    }

    /// Resolves a cursor and checks that the request still matches it.
    pub fn resume(&self, cursor: &Cursor, expected: &ReadBinding) -> Result<usize, ReadError> {
        let Some(entry) = self.cursors.get(cursor.as_str()) else {
            return Err(ReadError::ReadExpired {
                scope: expected.scope.clone(),
            });
        };
        if &entry.binding != expected {
            return Err(ReadError::CursorMismatch {
                scope: expected.scope.clone(),
            });
        }
        Ok(entry.offset)
    }

    /// Resolves an opaque cursor token without exposing its type.
    ///
    /// A token from another state, scope, projection, query, or order is a
    /// `CURSOR_MISMATCH`; an unknown or evicted token is `READ_EXPIRED`.
    pub fn resume_str(&self, token: &str, expected: &ReadBinding) -> Result<usize, ReadError> {
        self.resume(&Cursor(token.to_owned()), expected)
    }

    /// Expires one cursor.
    pub fn expire(&mut self, cursor: &Cursor) {
        self.cursors.remove(cursor.as_str());
    }

    /// Drops page bindings while preserving the session's token sequence.
    pub fn expire_all(&mut self) {
        self.cursors.clear();
    }

    /// Number of live cursors.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cursors.len()
    }

    /// Whether no cursor is live.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cursors.is_empty()
    }
}

impl Default for ReadRegistry {
    fn default() -> Self {
        Self::new(64)
    }
}

/// The mandatory envelope on every read.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Envelope {
    /// Canonical state the read is pinned to.
    pub state_id: StateId,
    /// Delivered representation version.
    pub observation_id: ObservationId,
    /// Scope actually read.
    pub scope: ScopeId,
    /// How much of the scope was captured.
    pub coverage: Coverage,
    /// Whether the values are believed current.
    pub freshness: Freshness,
    /// Whether this page or a record was cut.
    pub truncated: bool,
    /// Why the result stopped or a record was reduced.
    pub omitted_reason: Option<String>,
    /// Continuation for the same binding.
    pub next_cursor: Option<Cursor>,
    /// Approximate token accounting.
    pub budget: BudgetEstimate,
}

/// Token accounting for one read.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct BudgetEstimate {
    /// Estimated tokens in this response.
    pub tokens: u64,
    /// Whether a tokenizer measured the result.
    pub approximate: bool,
    /// Caller budget, when one was supplied.
    pub limit: Option<u64>,
}

/// The context every read must carry.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReadContext {
    /// Pinned state.
    pub state_id: StateId,
    /// Delivered representation version.
    pub observation_id: ObservationId,
    /// Scope being read.
    pub scope: ScopeId,
    /// Coverage of that scope.
    pub coverage: Coverage,
    /// Freshness of that scope.
    pub freshness: Freshness,
    /// Projection algorithm version.
    pub projection: String,
}

/// One record offered to the budgeter.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Record {
    /// Stable identifier. Never omitted.
    pub id: String,
    /// The record's fields.
    pub fields: BTreeMap<String, String>,
    /// Estimated token cost when all fields are present.
    pub cost: u64,
    /// How to fetch a single omitted field later.
    pub fetch: String,
}

/// A record as delivered.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct RecordView {
    /// Stable identifier. Never omitted.
    pub id: String,
    /// Included fields.
    pub fields: BTreeMap<String, String>,
    /// Fields omitted because the record was too large.
    pub omitted_fields: Vec<String>,
    /// How to fetch the omitted fields.
    pub fetch: Option<String>,
}

/// A bounded page of records.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ReadPage {
    /// Mandatory envelope.
    pub envelope: Envelope,
    /// Included records in business order.
    pub records: Vec<RecordView>,
    /// Reason each reduced record was reduced.
    pub omitted: BTreeMap<String, String>,
}

/// A read error. It always names the scope it applies to.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReadError {
    /// The budget cannot fit even the envelope.
    BudgetTooSmall {
        /// Scope.
        scope: ScopeId,
        /// Minimum estimated tokens.
        minimum: u64,
        /// Supplied budget.
        supplied: u64,
    },
    /// The cursor is no longer stored.
    ReadExpired {
        /// Scope.
        scope: ScopeId,
    },
    /// The cursor belongs to another state, scope, query, projection, or order.
    CursorMismatch {
        /// Scope.
        scope: ScopeId,
    },
    /// The requested field was not captured.
    NeedsObservation {
        /// Scope.
        scope: ScopeId,
        /// Missing field or field set.
        field: String,
        /// Why it is missing.
        reason: String,
    },
}

impl ReadError {
    /// Stable error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::BudgetTooSmall { .. } => "BUDGET_TOO_SMALL",
            Self::ReadExpired { .. } => "READ_EXPIRED",
            Self::CursorMismatch { .. } => "CURSOR_MISMATCH",
            Self::NeedsObservation { .. } => "NEEDS_OBSERVATION",
        }
    }

    /// Affected scope.
    #[must_use]
    pub fn scope(&self) -> &ScopeId {
        match self {
            Self::BudgetTooSmall { scope, .. }
            | Self::ReadExpired { scope }
            | Self::CursorMismatch { scope }
            | Self::NeedsObservation { scope, .. } => scope,
        }
    }

    /// The envelope to return with this error.
    ///
    /// Errors carry the same state, scope, coverage, and freshness fields as
    /// successful reads; they are marked truncated with the error code as the
    /// omission reason.
    #[must_use]
    pub fn envelope(&self, context: &ReadContext, budget: Option<u64>) -> Envelope {
        Envelope {
            state_id: context.state_id,
            observation_id: context.observation_id,
            scope: self.scope().clone(),
            coverage: context.coverage,
            freshness: context.freshness,
            truncated: true,
            omitted_reason: Some(self.code().to_owned()),
            next_cursor: None,
            budget: BudgetEstimate {
                tokens: envelope_cost(context),
                approximate: true,
                limit: budget,
            },
        }
    }

    /// A recovery path for the caller.
    #[must_use]
    pub fn recovery(&self) -> &'static str {
        match self {
            Self::BudgetTooSmall { .. } => "increase budget or read a smaller scope",
            Self::ReadExpired { .. } => "request a new overview",
            Self::CursorMismatch { .. } => "repeat the read with the original binding",
            Self::NeedsObservation { .. } => "refresh the scope explicitly",
        }
    }
}

/// Reads a state or a continuation of one, applying a whole-record budget.
///
/// `budget == None` means no limit. A record larger than the remaining budget
/// is returned as its identifier plus `omitted_fields` and a fetch hint, which
/// still counts against the budget.
pub fn read(
    context: &ReadContext,
    binding: &ReadBinding,
    records: &[Record],
    budget: Option<u64>,
    registry: &mut ReadRegistry,
    cursor: Option<&Cursor>,
) -> Result<ReadPage, ReadError> {
    let envelope_cost = envelope_cost(context);
    if let Some(limit) = budget
        && limit < envelope_cost
    {
        return Err(ReadError::BudgetTooSmall {
            scope: context.scope.clone(),
            minimum: envelope_cost,
            supplied: limit,
        });
    }

    let start = match cursor {
        Some(cursor) => registry.resume(cursor, binding)?,
        None => 0,
    };
    if start > records.len() {
        return Err(ReadError::ReadExpired {
            scope: context.scope.clone(),
        });
    }

    let mut spent = envelope_cost;
    let mut views = Vec::new();
    let mut omitted = BTreeMap::new();
    let mut index = start;
    let mut reduced = false;

    while let Some(record) = records.get(index) {
        let room = budget.map_or(u64::MAX, |limit| limit.saturating_sub(spent));
        if record.cost <= room {
            views.push(RecordView {
                id: record.id.clone(),
                fields: record.fields.clone(),
                omitted_fields: Vec::new(),
                fetch: None,
            });
            spent = spent.saturating_add(record.cost);
            index += 1;
            continue;
        }

        let identifier_cost = estimate_tokens(&record.id).saturating_add(4);
        if identifier_cost <= room {
            let mut fields = BTreeMap::new();
            if let Some(value) = record.fields.get("id") {
                fields.insert("id".to_owned(), value.clone());
            }
            omitted.insert(
                record.id.clone(),
                "record exceeds the remaining budget".to_owned(),
            );
            views.push(RecordView {
                id: record.id.clone(),
                fields,
                omitted_fields: record.fields.keys().cloned().collect(),
                fetch: Some(record.fetch.clone()),
            });
            spent = spent.saturating_add(identifier_cost);
            index += 1;
            reduced = true;
            continue;
        }
        break;
    }

    let has_more = index < records.len();
    let next_cursor = if has_more {
        Some(registry.mint(binding.clone(), index)?)
    } else {
        None
    };
    let omitted_reason = if reduced {
        Some("record exceeds the remaining budget; fetch omitted fields".to_owned())
    } else if has_more {
        Some("budget reached; continue with next_cursor".to_owned())
    } else {
        None
    };

    Ok(ReadPage {
        envelope: Envelope {
            state_id: context.state_id,
            observation_id: context.observation_id,
            scope: context.scope.clone(),
            coverage: context.coverage,
            freshness: context.freshness,
            truncated: has_more || reduced,
            omitted_reason,
            next_cursor,
            budget: BudgetEstimate {
                tokens: spent,
                approximate: true,
                limit: budget,
            },
        },
        records: views,
        omitted,
    })
}

/// A query result plus its budgeted page.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct QueryPage {
    /// Structured query answer.
    pub result: QueryResult,
    /// Budgeted records for the definite matches.
    pub page: ReadPage,
}

/// Runs a structured query and returns a budgeted page of matches.
///
/// The cursor binding includes the canonical predicate description, so a
/// changed query cannot silently continue an old cursor.
pub fn read_query(
    context: &ReadContext,
    binding: &ReadBinding,
    projection: &Projection,
    predicate: &Predicate,
    budget: Option<u64>,
    registry: &mut ReadRegistry,
    cursor: Option<&Cursor>,
) -> Result<QueryPage, ReadError> {
    let result = query(
        projection,
        context.scope.clone(),
        context.coverage,
        predicate,
    );
    let records = result
        .definite_matches
        .iter()
        .filter_map(|id| projection.entity(*id))
        .map(|entity| entity_record(projection, entity))
        .collect::<Vec<_>>();
    let mut binding = binding.clone();
    binding.query.clone_from(&result.criteria);
    let page = read(context, &binding, &records, budget, registry, cursor)?;
    Ok(QueryPage { result, page })
}

/// One read in a batch. All reads must share one state, but may use scopes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BatchRead {
    /// Read context for this scope.
    pub context: ReadContext,
    /// Cursor binding for this read.
    pub binding: ReadBinding,
    /// Records offered to the shared budget.
    pub records: Vec<Record>,
}

/// Runs several independent reads of one state under one budget.
///
/// The reads are sequential and each returns its own envelope. The shared
/// budget is reduced by the estimated cost of every page.
pub fn read_batch(
    batches: &[BatchRead],
    budget: Option<u64>,
    registry: &mut ReadRegistry,
) -> Result<Vec<ReadPage>, ReadError> {
    let mut remaining = budget;
    let mut pages = Vec::with_capacity(batches.len());
    for batch in batches {
        let page = read(
            &batch.context,
            &batch.binding,
            &batch.records,
            remaining,
            registry,
            None,
        )?;
        if let Some(remaining) = &mut remaining {
            *remaining = remaining.saturating_sub(page.envelope.budget.tokens);
        }
        pages.push(page);
    }
    Ok(pages)
}

/// The overview catalog: every region, including ones not expanded yet.
#[must_use]
pub fn overview_records(projection: &Projection) -> Vec<Record> {
    let mut records = Vec::new();
    for (index, change) in projection.global.iter().enumerate() {
        let mut fields = BTreeMap::new();
        fields.insert("kind".to_owned(), format!("{:?}", change.kind));
        fields.insert("detail".to_owned(), change.detail.clone());
        if let Some(scope) = &change.scope {
            fields.insert("scope".to_owned(), scope.to_string());
        }
        records.push(record(
            format!("change:{index}"),
            fields,
            format!("state.expand?change={index}"),
        ));
    }
    records.extend(projection.regions.iter().map(|region| {
        let mut fields = BTreeMap::new();
        fields.insert("kind".to_owned(), format!("{:?}", region.kind));
        if let Some(name) = &region.name {
            fields.insert("name".to_owned(), name.clone());
        }
        fields.insert("entities".to_owned(), region.entities.len().to_string());
        record(
            format!("region:{}", region.id),
            fields,
            format!("state.expand?region={}", region.id),
        )
    }));
    records
}

/// One region expanded to its entities and their actions.
#[must_use]
pub fn expand_region_records(projection: &Projection, region: RegionId) -> Vec<Record> {
    expand_region_records_form(projection, region, ObservationForm::Facts)
}

/// One region expanded in the requested observation form.
#[must_use]
pub fn expand_region_records_form(
    projection: &Projection,
    region: RegionId,
    form: ObservationForm,
) -> Vec<Record> {
    let Some(region) = projection.region(region) else {
        return Vec::new();
    };
    region
        .entities
        .iter()
        .filter_map(|id| projection.entity(*id))
        .flat_map(|entity| entity_records(projection, entity, form))
        .collect()
}

/// One entity expanded to its facts and actions.
#[must_use]
pub fn expand_entity_records(projection: &Projection, entity: EntityId) -> Vec<Record> {
    expand_entity_records_form(projection, entity, ObservationForm::Facts)
}

/// One entity expanded in the requested observation form.
#[must_use]
pub fn expand_entity_records_form(
    projection: &Projection,
    entity: EntityId,
    form: ObservationForm,
) -> Vec<Record> {
    projection
        .entity(entity)
        .map(|entity| entity_records(projection, entity, form))
        .unwrap_or_default()
}

/// Full available view: the catalog followed by every entity in business order.
#[must_use]
pub fn full_view_records(projection: &Projection) -> Vec<Record> {
    full_view_records_form(projection, ObservationForm::Facts)
}

/// Full available view in the requested observation form.
///
/// `Facts` presents one flat row per entity with facts and action names.
/// `Entities` adds explicit entity ids and separate action records, so a
/// caller can address one action without parsing a display string.
#[must_use]
pub fn full_view_records_form(projection: &Projection, form: ObservationForm) -> Vec<Record> {
    let mut records = overview_records(projection);
    records.extend(
        projection
            .entities
            .iter()
            .flat_map(|entity| entity_records(projection, entity, form)),
    );
    records
}

fn entity_records(projection: &Projection, entity: &Entity, form: ObservationForm) -> Vec<Record> {
    match form {
        ObservationForm::Facts => vec![entity_record(projection, entity)],
        ObservationForm::Entities => {
            let mut records = vec![entity_link_record(entity)];
            records.extend(entity.actions.iter().filter_map(|id| {
                projection
                    .action(*id)
                    .map(|action| action_record(action.id.get(), entity, action))
            }));
            records
        }
    }
}

fn entity_link_record(entity: &Entity) -> Record {
    let mut fields = BTreeMap::new();
    fields.insert("entity".to_owned(), entity.id.to_string());
    fields.insert("region".to_owned(), entity.region.to_string());
    fields.insert("role".to_owned(), entity.role.clone());
    if let Some(label) = &entity.label {
        fields.insert("label".to_owned(), label.clone());
    }
    let facts = facts_field(entity);
    if !facts.is_empty() {
        fields.insert("facts".to_owned(), facts);
    }
    let actions = entity
        .actions
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" ");
    if !actions.is_empty() {
        fields.insert("actions".to_owned(), actions);
    }
    record(
        format!("entity:{}", entity.id),
        fields,
        format!("state.expand?entity={}", entity.id),
    )
}

fn action_record(id: u32, entity: &Entity, action: &crate::projection::ProjectedAction) -> Record {
    let mut fields = BTreeMap::new();
    fields.insert("entity".to_owned(), entity.id.to_string());
    fields.insert("kind".to_owned(), format!("{:?}", action.kind));
    fields.insert("role".to_owned(), action.role.clone());
    fields.insert("name".to_owned(), action.name.clone());
    if let Some(heading) = &action.heading {
        fields.insert("heading".to_owned(), heading.clone());
    }
    fields.insert("node".to_owned(), action.node_ref.to_string());
    record(
        format!("action:{id}"),
        fields,
        format!("state.expand?action={id}"),
    )
}

fn entity_record(projection: &Projection, entity: &Entity) -> Record {
    let mut fields = BTreeMap::new();
    if let Some(label) = &entity.label {
        fields.insert("label".to_owned(), label.clone());
    }
    fields.insert("region".to_owned(), entity.region.to_string());
    let facts = facts_field(entity);
    if !facts.is_empty() {
        fields.insert("facts".to_owned(), facts);
    }
    let actions = entity
        .actions
        .iter()
        .filter_map(|id| projection.action(*id))
        .map(|action| {
            if let Some(heading) = &action.heading {
                fields.insert(format!("heading:{}", action.id), heading.clone());
            }
            format!("{:?}:{}", action.kind, action.name)
        })
        .collect::<Vec<_>>()
        .join(" | ");
    if !actions.is_empty() {
        fields.insert("actions".to_owned(), actions);
    }
    record(
        format!("entity:{}", entity.id),
        fields,
        format!("state.expand?entity={}", entity.id),
    )
}

fn facts_field(entity: &Entity) -> String {
    entity
        .facts
        .iter()
        .map(|(name, fact)| format!("{name}={:?}", fact.value))
        .collect::<Vec<_>>()
        .join("; ")
}

fn record(id: String, fields: BTreeMap<String, String>, fetch: String) -> Record {
    let cost = fields.iter().fold(8_u64, |cost, (name, value)| {
        cost.saturating_add(estimate_tokens(name))
            .saturating_add(estimate_tokens(value))
            .saturating_add(2)
    });
    Record {
        id,
        fields,
        cost,
        fetch,
    }
}

/// Fails with `NEEDS_OBSERVATION` unless the scope was captured for this field.
pub fn require_observed(context: &ReadContext, field: &str) -> Result<(), ReadError> {
    match context.coverage {
        Coverage::CompleteInScope | Coverage::Partial => Ok(()),
        Coverage::Unobserved => Err(ReadError::NeedsObservation {
            scope: context.scope.clone(),
            field: field.to_owned(),
            reason: "scope was not captured".to_owned(),
        }),
        Coverage::Unsupported => Err(ReadError::NeedsObservation {
            scope: context.scope.clone(),
            field: field.to_owned(),
            reason: "adapter does not support this data".to_owned(),
        }),
    }
}

fn envelope_cost(context: &ReadContext) -> u64 {
    let mut cost = ENVELOPE_MIN_TOKENS;
    cost = cost.saturating_add(estimate_tokens(context.scope.as_str()));
    cost = cost.saturating_add(estimate_tokens(&context.projection));
    cost
}

/// Deliberately simple, deterministic estimate: four characters per token.
///
/// It is marked approximate in every envelope because no tokenizer is used.
#[must_use]
pub fn estimate_tokens(text: &str) -> u64 {
    let chars = u64::try_from(text.chars().count()).unwrap_or(u64::MAX);
    chars.div_ceil(4)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn context(coverage: Coverage) -> ReadContext {
        ReadContext {
            state_id: StateId::new(7),
            observation_id: ObservationId::new(3),
            scope: ScopeId::from("orders"),
            coverage,
            freshness: Freshness::Observed {
                checked_at: crate::coverage::Timestamp::from_millis(10),
            },
            projection: "v0.1".to_owned(),
        }
    }

    fn binding() -> ReadBinding {
        ReadBinding {
            state_id: StateId::new(7),
            scope: ScopeId::from("orders"),
            projection: "v0.1".to_owned(),
            query: "none".to_owned(),
            order: "orders".to_owned(),
        }
    }

    fn records(count: usize) -> Vec<Record> {
        (0..count)
            .map(|index| Record {
                id: format!("order-{index}"),
                fields: [("status".to_owned(), "pending".to_owned())]
                    .into_iter()
                    .collect(),
                cost: 10,
                fetch: format!("state.expand?record=order-{index}"),
            })
            .collect()
    }

    #[test]
    fn envelope_is_present_and_budget_is_whole_record() {
        let context = context(Coverage::CompleteInScope);
        let mut registry = ReadRegistry::new(8);
        let page = read(
            &context,
            &binding(),
            &records(3),
            Some(ENVELOPE_MIN_TOKENS + 36),
            &mut registry,
            None,
        )
        .expect("read");

        assert_eq!(page.records.len(), 3);
        assert!(!page.envelope.truncated);
        assert_eq!(page.envelope.state_id, StateId::new(7));
        assert_eq!(page.envelope.observation_id, ObservationId::new(3));
        assert!(page.envelope.budget.approximate);
        assert_eq!(page.envelope.budget.limit, Some(ENVELOPE_MIN_TOKENS + 36));
    }

    #[test]
    fn budget_too_small_names_the_scope() {
        let context = context(Coverage::CompleteInScope);
        let mut registry = ReadRegistry::new(8);
        let error = read(
            &context,
            &binding(),
            &records(1),
            Some(1),
            &mut registry,
            None,
        )
        .expect_err("budget too small");
        assert_eq!(error.code(), "BUDGET_TOO_SMALL");
        assert_eq!(error.scope().as_str(), "orders");
        let envelope = error.envelope(&context, Some(1));
        assert_eq!(envelope.omitted_reason.as_deref(), Some("BUDGET_TOO_SMALL"));
        assert_eq!(envelope.scope.as_str(), "orders");
        assert_eq!(error.recovery(), "increase budget or read a smaller scope");
    }

    #[test]
    fn cursor_continues_the_same_binding_and_expires() {
        let context = context(Coverage::CompleteInScope);
        let mut registry = ReadRegistry::new(8);
        let first = read(
            &context,
            &binding(),
            &records(3),
            Some(ENVELOPE_MIN_TOKENS + 12),
            &mut registry,
            None,
        )
        .expect("first page");
        assert!(first.envelope.truncated);
        let cursor = first.envelope.next_cursor.clone().expect("cursor");
        assert_eq!(first.records.len(), 1);

        let second = read(
            &context,
            &binding(),
            &records(3),
            Some(ENVELOPE_MIN_TOKENS + 12),
            &mut registry,
            Some(&cursor),
        )
        .expect("second page");
        assert_eq!(second.records[0].id, "order-1");

        registry.expire(&cursor);
        let error = read(
            &context,
            &binding(),
            &records(3),
            None,
            &mut registry,
            Some(&cursor),
        )
        .expect_err("expired");
        assert_eq!(error.code(), "READ_EXPIRED");
    }

    #[test]
    fn cursor_lifetime_survives_every_short_reset_and_eviction_sequence() {
        for capacity in 1..=3 {
            for mut schedule in 0..3_usize.pow(7) {
                let mut registry = ReadRegistry::new(capacity);
                let mut issued = Vec::new();
                let mut live = std::collections::VecDeque::new();
                for step in 0..7 {
                    match schedule % 3 {
                        0 => {
                            issued.push((registry.mint(binding(), step).expect("cursor"), step));
                            live.push_back(step);
                            if live.len() > capacity {
                                live.pop_front();
                            }
                        }
                        1 => {
                            registry.expire_all();
                            live.clear();
                        }
                        _ => {
                            if let Some((cursor, offset)) = issued.last() {
                                registry.expire(cursor);
                                live.retain(|entry| entry != offset);
                            }
                        }
                    }
                    schedule /= 3;
                    assert_eq!(registry.len(), live.len());
                    for (cursor, offset) in &issued {
                        let result = registry.resume(cursor, &binding());
                        if live.contains(offset) {
                            assert_eq!(result, Ok(*offset));
                        } else {
                            assert!(matches!(result, Err(ReadError::ReadExpired { .. })));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn cursor_exhaustion_cannot_rebind_or_evict_the_last_token() {
        let mut registry = ReadRegistry::new(1);
        registry.next = u64::MAX - 1;
        let last = registry.mint(binding(), 3).expect("last cursor");
        assert!(matches!(
            registry.mint(binding(), 8),
            Err(ReadError::ReadExpired { .. })
        ));
        assert_eq!(registry.resume(&last, &binding()), Ok(3));
    }

    #[test]
    fn changed_projection_is_a_cursor_mismatch() {
        let context = context(Coverage::CompleteInScope);
        let mut registry = ReadRegistry::new(8);
        let first = read(
            &context,
            &binding(),
            &records(2),
            Some(ENVELOPE_MIN_TOKENS + 12),
            &mut registry,
            None,
        )
        .expect("first page");
        let cursor = first.envelope.next_cursor.expect("cursor");

        let mut changed = binding();
        changed.projection = "v0.2".to_owned();
        let error = read(
            &context,
            &changed,
            &records(2),
            None,
            &mut registry,
            Some(&cursor),
        )
        .expect_err("mismatch");
        assert_eq!(error.code(), "CURSOR_MISMATCH");
    }

    #[test]
    fn oversized_record_is_reduced_but_fetchable() {
        let context = context(Coverage::CompleteInScope);
        let mut registry = ReadRegistry::new(8);
        let mut record = records(1).remove(0);
        record.cost = 1_000;
        let page = read(
            &context,
            &binding(),
            &[record],
            Some(ENVELOPE_MIN_TOKENS + 20),
            &mut registry,
            None,
        )
        .expect("reduced record");

        assert_eq!(page.records.len(), 1);
        assert_eq!(page.records[0].id, "order-0");
        assert!(page.records[0].fields.is_empty());
        assert_eq!(page.records[0].omitted_fields, vec!["status".to_owned()]);
        assert!(page.records[0].fetch.is_some());
        assert!(page.envelope.truncated);
        assert!(page.omitted.contains_key("order-0"));
    }

    pub(crate) fn projection() -> crate::projection::Projection {
        use crate::builder::{CaptureEnvelope, StateBuilder};
        use crate::capture::{DocumentCapture, DomNodeCapture, NodeType, PageCapture, Rect};
        use crate::coverage::Timestamp;
        use crate::ids::{ConnectionEpoch, DocumentEpoch, FrameId, TargetId};
        use crate::projection::SemanticProjector;

        let node = |backend, parent, name: &str, attributes: &[(&str, &str)]| DomNodeCapture {
            backend_node_id: backend,
            parent,
            node_type: match name {
                "#text" => NodeType::Text,
                "#document" => NodeType::Document,
                _ => NodeType::Element,
            },
            node_name: name.to_owned(),
            node_value: (name == "#text").then(|| "Approve".to_owned()),
            current_value: None,
            selected_option: None,
            attributes: attributes
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
            ax_node_id: None,
            layout: Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            }),
            computed_style: BTreeMap::new(),
            click_listener: None,
        };
        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: crate::coverage::Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "https://example.test/".to_owned(),
                title: "Fixture".to_owned(),
                nodes: vec![
                    node(1, None, "#document", &[]),
                    node(2, Some(0), "FORM", &[("aria-label", "Order")]),
                    node(3, Some(1), "BUTTON", &[("aria-label", "Approve")]),
                ],
            }],
            ax_nodes: Vec::new(),
            scopes: [(ScopeId::from("orders"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
            issues: Vec::new(),
        };
        let state = StateBuilder::new(ConnectionEpoch::new(1))
            .accept(&CaptureEnvelope {
                generation: 1,
                capture,
            })
            .expect("state")
            .state;
        SemanticProjector::flat(&state)
    }

    #[test]
    fn overview_and_full_view_keep_the_catalog() {
        let projection = projection();
        let overview = overview_records(&projection);
        let regions = overview
            .iter()
            .filter(|record| record.id.starts_with("region:"))
            .collect::<Vec<_>>();
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].fields["kind"], "Form");
        assert_eq!(regions[0].fields["name"], "Order");
        assert!(
            overview
                .iter()
                .any(|record| record.fields["kind"] == "Page"),
            "overview reports the current page"
        );

        let full = full_view_records(&projection);
        assert_eq!(full.len(), overview.len() + projection.entities.len());
        assert!(full.iter().any(|record| record.id.starts_with("entity:")));
    }

    #[test]
    fn batch_reads_share_one_budget() {
        let projection = projection();
        let context = context(Coverage::CompleteInScope);
        let batch = BatchRead {
            context: context.clone(),
            binding: binding(),
            records: overview_records(&projection),
        };
        let mut registry = ReadRegistry::new(4);
        let pages = read_batch(
            &[batch.clone(), batch],
            Some(ENVELOPE_MIN_TOKENS * 2 + 8),
            &mut registry,
        )
        .expect_err("second read no longer fits");
        assert_eq!(pages.code(), "BUDGET_TOO_SMALL");
    }

    #[test]
    fn unobserved_field_requires_refresh() {
        let context = context(Coverage::Unobserved);
        let error = require_observed(&context, "status").expect_err("needs observation");
        assert_eq!(error.code(), "NEEDS_OBSERVATION");
        assert_eq!(error.scope().as_str(), "orders");
    }
}
