//! Direct out-of-process frames: sample in child document coordinates,
//! validate both compositor hits, dispatch the pointer in the owning page.
use super::{AdapterError, CdpAdapter, NodeRef, TargetId, TargetKind, coordinate, json};

impl CdpAdapter {
    pub(super) fn owner_page(&self, target: TargetId) -> Option<TargetId> {
        let child = self.target_by_id.get(&target)?;
        if !child.present || child.kind != TargetKind::Iframe {
            return None;
        }
        let parent = self.oopif_frames.direct.get(&child.cdp_id)?;
        let id = *self.target_id_by_cdp.get(parent)?;
        let page = self.target_by_id.get(&id)?;
        (page.present && page.kind == TargetKind::Page).then_some(id)
    }

    pub(super) fn owner_offset(
        &mut self,
        node: NodeRef,
    ) -> Result<(f64, f64, TargetId, u64), AdapterError> {
        let target = node.target();
        let unavailable = || AdapterError::FrameUnavailable {
            target,
            frame: node.frame(),
            reason: "unverified iframe owner or unsupported transform".into(),
        };
        let page = self.owner_page(target).ok_or_else(unavailable)?;
        let session = self.ensure_session(page)?;
        let id = self.target_by_id[&target].cdp_id.clone();
        let owner =
            self.call(Some(&session), "DOM.getFrameOwner", json!({"frameId":id}))?["backendNodeId"]
                .as_u64()
                .ok_or_else(unavailable)?;
        let model = self.call(
            Some(&session),
            "DOM.getBoxModel",
            json!({"backendNodeId":owner}),
        )?;
        let quad = &model["model"]["content"];
        let at = |i: usize| quad[i].as_f64().ok_or_else(unavailable);
        let (x, y) = (at(0)?, at(1)?);
        let child = self.ensure_session(target)?;
        let metrics = self.call(Some(&child), "Page.getLayoutMetrics", json!({}))?;
        let view = &metrics["cssLayoutViewport"];
        let w = view["clientWidth"].as_f64().ok_or_else(unavailable)?;
        let h = view["clientHeight"].as_f64().ok_or_else(unavailable)?;
        for (i, expected) in [x + w, y, x + w, y + h, x, y + h].into_iter().enumerate() {
            if (at(i + 2)? - expected).abs() > 0.001 {
                return Err(unavailable());
            }
        }
        let (px, py) = self.viewport_offset(&session)?;
        Ok((
            x + px - view["pageX"].as_f64().ok_or_else(unavailable)?,
            y + py - view["pageY"].as_f64().ok_or_else(unavailable)?,
            page,
            owner,
        ))
    }

    pub(super) fn local_hit(
        &mut self,
        node: NodeRef,
        x: f64,
        y: f64,
    ) -> Result<(f64, f64), AdapterError> {
        let target = node.target();
        if self.target_by_id[&target].kind == TargetKind::Page {
            return Ok((x, y));
        }
        let (dx, dy, page, owner) = self.owner_offset(node)?;
        let session = self.ensure_session(page)?;
        let hit = self.call(
            Some(&session),
            "DOM.getNodeForLocation",
            json!({"x":coordinate(x),"y":coordinate(y)}),
        )?;
        if hit["backendNodeId"] != owner || hit["frameId"] != self.target_by_id[&page].cdp_id {
            return Err(AdapterError::FrameUnavailable {
                target,
                frame: node.frame(),
                reason: "frame owner covered or clipped".into(),
            });
        }
        Ok((x - dx, y - dy))
    }
}
