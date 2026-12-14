//! One materialized MCP page view, independent of the projection patch.
use super::{Value, json, required_u64};
use crate::session::DeltaView;
use serde_json::Map;

const REUSABLE: [&str; 8] = [
    "select_arguments",
    "actions",
    "entities",
    "regions",
    "controls",
    "control_groups",
    "data",
    "surface",
];

#[derive(Default)]
pub(super) struct Delivery {
    last: Option<(u64, Map<String, Value>)>,
    ambiguous: bool,
}

pub(super) fn schema() -> Value {
    json!({"type":"integer","minimum":1,"description":"Only if retaining the previous page view: reuse fields named in reuse.fields from this observation. Otherwise returns a full checkpoint. Replaces base_observation_id."})
}

pub(super) fn applied(args: &Value, base: Option<u64>) -> Result<Option<u64>, String> {
    if args.get("applied_observation_id").is_none() {
        return Ok(None);
    }
    let id = required_u64(args, "applied_observation_id")?;
    if id == 0 || base.is_some() {
        return Err("use a positive applied_observation_id instead of base_observation_id".into());
    }
    Ok(Some(id))
}

impl Delivery {
    pub(super) fn send(
        &mut self,
        mut view: Value,
        applied: Option<u64>,
        proof: Option<&DeltaView>,
    ) -> Value {
        let id = view["observation_id"].as_u64().expect("page observation");
        let fields: Map<_, _> = REUSABLE
            .iter()
            .filter_map(|&key| view.get(key).map(|v| (key.to_owned(), v.clone())))
            .collect();
        let previous = self.last.take();
        let ambiguous = self.ambiguous;
        self.ambiguous = previous
            .as_ref()
            .is_some_and(|(old, values)| *old == id && (ambiguous || *values != fields));
        self.last = Some((id, fields));
        let Some(base) = applied else { return view };
        let Some((_, prior)) = previous.filter(|(old, _)| *old == base && !ambiguous) else {
            view["checkpoint"] = "missing_or_ambiguous_delivery".into();
            return view;
        };
        if !proof.is_some_and(|d| {
            d.base_observation_id == base
                && d.to_observation_id == id
                && !d.checkpoint_required
                && d.patch.is_some()
        }) {
            view["checkpoint"] = "unsafe_base".into();
            return view;
        }
        let keys: Vec<_> = REUSABLE
            .into_iter()
            .filter(|&k| prior.get(k).is_some_and(|p| Some(p) == view.get(k)))
            .collect();
        let marker = json!({"observation_id":base,"fields":keys});
        // Each removed field includes its quoted ASCII key, colon and comma.
        let saved: usize = keys
            .iter()
            .map(|k| k.len() + 4 + view[k].to_string().len())
            .sum();
        if saved <= marker.to_string().len() + 8 {
            view["checkpoint"] = "no_savings".into();
            return view;
        }
        let object = view.as_object_mut().expect("page object");
        for key in keys {
            object.remove(key);
        }
        object.insert("reuse".into(), marker);
        view
    }
}
