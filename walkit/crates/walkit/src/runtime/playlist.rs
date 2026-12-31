// SPDX-License-Identifier: GPL-3.0-or-later
//! Resolve the playlist once per container, never by walking the tree on a timer.
use super::{ContainerId, Kind, ObjId, SkinRuntime, WindowId, PLAYLIST_GUID};
use crate::xml::{self, XmlNode};

const THEMED_PLAYLIST: &str = "walkit.themed.playlist";

impl SkinRuntime {
    pub(super) fn playlist_id(raw: &str) -> bool {
        let raw = raw.trim();
        let id = if raw.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("guid:")) {
            raw[5..].trim()
        } else { raw };
        let id = id.trim_matches(['{', '}']).trim();
        ["pl", "playlist", "pledit", "playlist editor", PLAYLIST_GUID].iter().any(|s| id.eq_ignore_ascii_case(s))
    }

    pub(super) fn template_has_playlist(node: &XmlNode) -> bool {
        (super::HOLDER_TAGS.contains(&node.name.as_str())
            && Self::holds(&node.attrs, PLAYLIST_GUID))
            || node.children.iter().any(|child| Self::template_has_playlist(child))
    }

    pub(super) fn playlist_content(&self, o: ObjId) -> bool {
        let obj = &self.objects[o];
        matches!(obj.kind, Kind::PlaylistView(_))
            || obj.children().iter().any(|&child| self.playlist_content(child))
    }

    pub(super) fn named_playlist_container(&self, c: ContainerId) -> bool {
        let ct = &self.containers[c];
        Self::playlist_id(&ct.id) || Self::holds(&ct.attrs, PLAYLIST_GUID)
            || ct.attr("primarycomponent").is_some_and(Self::playlist_id)
    }

    pub(super) fn index_playlist(&mut self, c: ContainerId) {
        let ct = &self.containers[c];
        let named = self.named_playlist_container(c);
        let layouts = ct.layouts.clone();
        if named {
            for &l in &layouts {
                self.bind_all_holders(l, PLAYLIST_GUID);
            }
        }
        if let Some(l) = layouts.into_iter().find(|&l| self.playlist_content(l)) {
            if (named || self.containers[c].dynamic) && !self.containers[c].current.is_some_and(|o| self.playlist_content(o)) {
                self.containers[c].current = Some(l);
            }
            if !self.playlist_windows.contains(&c) {
                self.playlist_windows.push(c);
            }
        }
    }

    pub(super) fn playlist_target(&self) -> Option<ContainerId> {
        if self.classic_skin { return self.container("pledit"); }
        if self.playlist_windows.is_empty() { return None; }
        let main = self.main_container();
        // The built-in fallback is last, even if it was indexed first during
        // MAKI startup before a Wasabi frame had attached its real content.
        // Keep an already open native window; otherwise prefer a static skin
        // playlist to a generic dynamic wrapper.
        let priority = |c: ContainerId| (
            Some(c) == self.playlist_fallback,
            self.containers[c].id == THEMED_PLAYLIST,
            !self.opened.contains(&c),
            self.containers[c].dynamic,
        );
        self.playlist_windows.iter().copied()
            .filter(|&c| Some(c) != main && !self.containers[c].closed)
            .min_by_key(|&c| priority(c))
    }

    /// Hidden standard frames can have pending XUI parameters. Deliver them on
    /// demand before choosing a fallback, never on the rendering timer.
    fn prepare_playlist_container(&mut self, c: ContainerId) {
        if self.containers[c].closed || self.playlist_windows.contains(&c) { return; }
        let mut stack = self.containers[c].layouts.clone();
        while let Some(o) = stack.pop() {
            if Self::is_standard_frame(&self.objects[o].base.tag) {
                self.deliver_xui_params(o);
            }
            stack.extend(self.objects[o].children().iter().copied());
        }
        self.index_playlist(c);
    }

    /// A skin without its own playlist container may still supply a standard
    /// frame. Reuse it and its declared content rectangle, with a real PlaylistView.
    fn build_themed_playlist(&mut self) {
        if self.container(THEMED_PLAYLIST).is_some() { return; }
        let Some((tag, area)) = ["wasabi:standardframe:status", "wasabi:standardframe:nostatus"]
            .into_iter().find_map(|tag| {
                let id = self.standard_frame_definition(tag)?;
                self.standard_frame_area(&id).map(|area| (tag, area))
            }) else { return; };
        let [x, y, w, h] = area;
        let nodes = xml::parse(&format!(r#"<container id="{THEMED_PLAYLIST}" name="Playlist Editor"
                component="guid:pl" default_visible="0">
            <layout id="normal" minimum_w="275" minimum_h="150" w="420" h="300">
                <{tag} x="0" y="0" w="0" h="0" relatw="1" relath="1">
                    <component id="list" param="guid:pl" x="{x}" y="{y}" w="{w}" h="{h}"
                        relatw="1" relath="1"/>
                </{tag}>
            </layout></container>"#));
        if let Some(node) = nodes.first() {
            let c = self.containers.len();
            self.build_container(node);
            if self.playlist_windows.contains(&c) {
                self.fit_viewport(c);
                self.host.log("playlist: using the skin's shared Wasabi frame");
            }
        }
    }

    pub(super) fn ensure_playlist(&mut self) -> Option<ContainerId> {
        if self.building_playlist || self.main_container().is_none() {
            return self.playlist_target();
        }
        self.building_playlist = true;
        // Resolve real declared containers, including a hidden frame not indexed
        // at startup, before falling back to a dynamic or generated window.
        let target = self.playlist_target();
        if target.is_none() || target == self.playlist_fallback
            || target.is_some_and(|c| self.containers[c].id == THEMED_PLAYLIST) {
            for c in 0..self.containers.len() {
                if self.named_playlist_container(c) && Some(c) != self.main_container()
                    && Some(c) != self.playlist_fallback
                    && self.containers[c].id != THEMED_PLAYLIST
                    && !self.containers[c].attr("dynamic").is_some_and(crate::gui::to_bool)
                {
                    self.prepare_playlist_container(c);
                }
            }
        }
        if self.playlist_target().is_none() {
            if let Some(t) = self.find_dynamic_template_for_component(PLAYLIST_GUID) {
                if let Some(c) = self.instantiate_dynamic_container(&t, Some(PLAYLIST_GUID), Some("Playlist")) {
                    // New template scripts are pending until the next layout pass.
                    if self.scripts_started && !self.playlist_windows.contains(&c) {
                        self.ensure_layout();
                        self.prepare_playlist_container(c);
                    }
                    if !self.playlist_windows.contains(&c) && !self.containers[c].closed {
                        self.close_dynamic_container(c);
                    }
                }
            }
        }
        if self.playlist_target().is_none() && self.host_actions
            && (self.objects.len() as i64) < super::MAX_OBJECTS - 2 {
            self.build_themed_playlist();
        }
        if self.playlist_target().is_none() && self.host_actions && (self.objects.len() as i64) < super::MAX_OBJECTS - 2 {
            // Same PlaylistView, selection and Player callbacks as a skin-provided list.
            let nodes = xml::parse(r#"<container id="walkit.playlist" name="Playlist" default_visible="0">
                <layout id="normal" w="420" h="300">
                    <component id="list" param="guid:pl" x="0" y="0" w="420" h="300"/>
                </layout></container>"#);
            if let Some(node) = nodes.first() {
                let c = self.containers.len();
                self.build_container(node);
                if self.playlist_windows.contains(&c) {
                    self.fit_viewport(c);
                    self.playlist_fallback = Some(c);
                }
            }
        }
        self.building_playlist = false;
        let target = self.playlist_target();
        if let Some(c) = target {
            // A late native window may have superseded either kind of backup.
            if let Some(fallback) = self.playlist_fallback.filter(|&fallback| fallback != c) {
                self.close_container(fallback);
            }
            if let Some(themed) = self.container(THEMED_PLAYLIST).filter(|&themed| themed != c) {
                self.close_container(themed);
            }
        }
        target
    }

    /// The playlist window in the live stack, including a dynamically bound holder.
    pub fn playlist_window(&self) -> Option<WindowId> {
        let c = self.playlist_target()?;
        let l = self.containers[c].current?;
        (self.opened.contains(&c) && self.objects[l].base.visible).then(|| self.window_id_of(l))
    }

    /// The host supplies window decorations only for the built-in list.
    pub fn is_playlist_fallback(&self, id: WindowId) -> bool {
        self.playlist_fallback.and_then(|c| self.containers[c].current)
            .is_some_and(|l| self.window_id_of(l) == id)
    }

    pub fn toggle_playlist(&mut self) {
        if let Some(id) = self.playlist_window() {
            self.close_window_by_id(id);
        } else {
            self.open_window("pl");
        }
    }
}
