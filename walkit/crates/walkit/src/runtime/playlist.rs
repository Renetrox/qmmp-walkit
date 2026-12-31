// SPDX-License-Identifier: GPL-3.0-or-later
//! Resolve the playlist once per container, never by walking the tree on a timer.
use super::{ContainerId, Kind, ObjId, SkinRuntime, WindowId, PLAYLIST_GUID};
use crate::xml::{self, XmlNode};

impl SkinRuntime {
    pub(super) fn playlist_id(raw: &str) -> bool {
        let raw = raw.trim();
        let id = if raw.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("guid:")) {
            raw[5..].trim()
        } else { raw };
        let id = id.trim_matches(['{', '}']).trim();
        ["pl", "playlist", "pledit", PLAYLIST_GUID].iter().any(|s| id.eq_ignore_ascii_case(s))
    }

    pub(super) fn template_has_playlist(node: &XmlNode) -> bool {
        (super::HOLDER_TAGS.contains(&node.name.as_str())
            && Self::holds(&node.attrs, PLAYLIST_GUID))
            || node.children.iter().any(|child| Self::template_has_playlist(child))
    }

    fn playlist_content(&self, o: ObjId) -> bool {
        let obj = &self.objects[o];
        matches!(obj.kind, Kind::PlaylistView(_))
            || obj.children().iter().any(|&child| self.playlist_content(child))
    }

    pub(super) fn index_playlist(&mut self, c: ContainerId) {
        let ct = &self.containers[c];
        let named = Self::playlist_id(&ct.id) || Self::holds(&ct.attrs, PLAYLIST_GUID)
            || ct.attr("primarycomponent").is_some_and(Self::playlist_id);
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
            !self.opened.contains(&c),
            self.containers[c].dynamic,
        );
        self.playlist_windows.iter().copied()
            .filter(|&c| Some(c) != main && !self.containers[c].closed)
            .min_by_key(|&c| priority(c))
    }

    pub(super) fn ensure_playlist(&mut self) -> Option<ContainerId> {
        if let Some(c) = self.playlist_target() {
            // If a late native playlist superseded a previously opened fallback,
            // do not leave two playlist windows on screen.
            if let Some(fallback) = self.playlist_fallback.filter(|&fallback| fallback != c) {
                self.close_container(fallback);
            }
            return Some(c);
        }
        if self.building_playlist || self.main_container().is_none() { return None; }
        self.building_playlist = true;
        if let Some(t) = self.find_dynamic_template_for_component(PLAYLIST_GUID) {
            if let Some(c) = self.instantiate_dynamic_container(&t, Some(PLAYLIST_GUID), Some("Playlist")) {
                if !self.playlist_windows.contains(&c) && !self.containers[c].closed {
                    self.close_dynamic_container(c);
                }
            }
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
        self.playlist_target()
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
