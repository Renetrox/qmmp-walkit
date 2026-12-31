// SPDX-License-Identifier: GPL-3.0-or-later

//! Dynamic containers: `System.newDynamicContainer`, `hold="@all@"` fallback from Wasabi base,
//! `Container.close` cleanup, and the host's `open_dynamic_window` / `window_content_rect` API.

use std::rc::Rc;

use super::{runtime, QuietHost, SkinRuntime};
use crate::draw::Rect;
use crate::files::{MemoryFiles, BASE_PREFIX};
use crate::host::{Clock, SkinSetup};
use crate::maki::{Handle, Value};
use crate::player::FakePlayer;
use crate::runtime::MAX_DYNAMIC_CONTAINERS;

const WASABI_BASE_XML: &str = concat!(
    r#"<WasabiXML version="1.0">"#,
    r#"<groupdef id="component.content.group">"#,
    r#"<WindowHolder id="holder" x="8" y="20" w="-16" h="-28" relatw="1" relath="1" hold="@ALL@"/>"#,
    r#"</groupdef>"#,
    r#"<container id="resizable_status" name=":componenttitle" dynamic="1" hold="@all@" default_x="275" default_y="0">"#,
    r#"<layout id="normal" minimum_w="275" minimum_h="120" w="275" h="120">"#,
    r#"<text id="title" text=":componenttitle" x="0" y="0" w="275" h="16"/>"#,
    r#"<group id="component.content.group" x="0" y="0" w="0" h="0" relatw="1" relath="1"/>"#,
    r#"</layout>"#,
    r#"</container>"#,
    r#"<container id="modal" name=":componenttitle" dynamic="1" hold="@all@">"#,
    r#"<layout id="normal" w="100" h="60"/>"#,
    r#"</container>"#,
    r#"</WasabiXML>"#,
);

fn runtime_with_wasabi(player_xml: &str, host_actions: bool) -> SkinRuntime {
    let mut files = MemoryFiles::new();
    let base_path = format!("{BASE_PREFIX}wasabi.xml");
    files.insert(&base_path, WASABI_BASE_XML.as_bytes());
    files.insert(
        "skin.xml",
        &br#"<WinampAbstractionLayer version="0.8"><include file="player.xml"/></WinampAbstractionLayer>"#[..],
    );
    files.insert("player.xml", player_xml.as_bytes());
    let clock: Clock = Rc::new(|| 0);
    let mut rt = SkinRuntime::new(
        Box::new(files),
        Box::new(QuietHost),
        Box::new(FakePlayer::new(clock.clone())),
        SkinSetup {
            host_actions,
            ..SkinSetup::default()
        },
        clock,
    );
    rt.set_view_size(Some((800, 600)));
    rt.load();
    rt.ensure_layout();
    rt
}

#[test]
fn system_new_dynamic_container_creates_shows_renames_and_closes_cleanly() {
    let mut rt = runtime(concat!(
        r#"<container id="main" name="Main" default_visible="1">"#,
        r#"<layout id="normal" w="200" h="100"/>"#,
        r#"</container>"#,
        r#"<container id="notifier" name="Notifier" dynamic="1" default_visible="0">"#,
        r#"<layout id="normal" w="160" h="60">"#,
        r#"<text id="heading" text=":componenttitle" x="0" y="0" w="160" h="16"/>"#,
        r#"</layout>"#,
        r#"</container>"#,
    ));
    rt.set_view_size(Some((800, 600)));
    rt.load();
    rt.ensure_layout();

    // attach a synthetic system entry so we can invoke System methods directly
    rt.systems.push(crate::maki::SystemObject {
        group: None,
        param: String::new(),
        script_id: "test".into(),
        started: true,
    });
    let sys = Handle::System(rt.systems.len() - 1);

    let call = |rt: &mut SkinRuntime, h: Handle, m: &str, args: &[Value]| -> Value {
        rt.maki_call(h, m, args)
            .unwrap_or_else(|| panic!("maki method {m} missing"))
    };

    let before = call(&mut rt, sys, "getnumcontainers", &[]).as_int();
    let created = call(
        &mut rt,
        sys,
        "newdynamiccontainer",
        &[Value::str("notifier")],
    );
    let c_handle = created.as_object().expect("dynamic container handle");

    assert_eq!(call(&mut rt, c_handle, "isdynamic", &[]).as_int(), 1);
    assert_eq!(
        call(
            &mut rt,
            sys,
            "isobjectvalid",
            std::slice::from_ref(&created)
        )
        .as_int(),
        1
    );
    assert_eq!(
        call(&mut rt, sys, "getnumcontainers", &[]).as_int(),
        before + 1
    );
    assert_eq!(rt.windows().len(), 1, "starts hidden until shown");

    let layout = call(&mut rt, c_handle, "getlayout", &[Value::str("normal")])
        .as_object()
        .expect("normal layout");
    assert_eq!(call(&mut rt, layout, "isvisible", &[]).as_int(), 0);

    // Layout.show() opens the dynamic container (as Winamp Modern's notifier.maki does)
    call(&mut rt, layout, "show", &[]);
    rt.ensure_layout();
    assert_eq!(call(&mut rt, layout, "isvisible", &[]).as_int(), 1);
    assert_eq!(rt.windows().len(), 2);

    call(&mut rt, c_handle, "setname", &[Value::str("Now Playing")]);
    assert_eq!(
        call(&mut rt, c_handle, "getname", &[]).as_string().as_ref(),
        "Now Playing"
    );

    // Container.close() closes and marks the dynamic instance invalid
    call(&mut rt, c_handle, "close", &[]);
    rt.ensure_layout();
    assert_eq!(rt.windows().len(), 1);
    assert_eq!(call(&mut rt, sys, "isobjectvalid", &[created]).as_int(), 0);
    assert_eq!(call(&mut rt, sys, "getnumcontainers", &[]).as_int(), before);

    // a second instantiation works cleanly
    let second = call(
        &mut rt,
        sys,
        "newdynamiccontainer",
        &[Value::str("notifier")],
    );
    let second_handle = second.as_object().expect("second dynamic container");
    assert_ne!(second_handle, c_handle);
    assert_eq!(call(&mut rt, sys, "isobjectvalid", &[second]).as_int(), 1);
}

#[test]
fn toggle_guid_falls_back_to_wasabi_base_hold_all_template() {
    let mut rt = runtime_with_wasabi(
        concat!(
            r#"<container id="main" name="Main" default_visible="1"><layout id="normal" w="200" h="40">"#,
            r#"<button id="ml" action="TOGGLE" param="guid:ml" x="0" y="0" w="30" h="20"/>"#,
            r#"<button id="flag" action="TOGGLE" param="not_a_window" x="40" y="0" w="30" h="20"/>"#,
            r#"</layout></container>"#,
        ),
        true,
    );
    assert_eq!(rt.windows().len(), 1);

    // clicking a non-window TOGGLE flips a flag without spawning a dynamic container
    rt.pointer_down(50, 10, 1);
    rt.pointer_up(50, 10);
    rt.ensure_layout();
    assert_eq!(rt.windows().len(), 1);

    // clicking TOGGLE guid:ml spawns Wasabi base's resizable_status container
    rt.pointer_down(10, 10, 2);
    rt.pointer_up(10, 10);
    rt.ensure_layout();
    assert_eq!(rt.windows().len(), 2, "dynamic Media Library window opens");
    let ml_btn = rt
        .objects
        .iter()
        .position(|o| o.base.id == "ml")
        .expect("ml button");
    assert!(rt.button_is_active(ml_btn), "ML toggle button lights up");

    let win_ids = rt.window_ids();
    let ml_win = win_ids[1];
    let info = rt.window_info(ml_win);
    assert_eq!(info.container, "resizable_status");
    assert_eq!(info.size, (275, 120));

    let content = rt
        .window_content_rect(ml_win)
        .expect("windowholder content rect");
    assert_eq!(content.width, 275 - 16);
    assert_eq!(content.height, 120 - 28);

    // clicking TOGGLE guid:ml again closes the dynamic container
    rt.pointer_down(10, 10, 3);
    rt.pointer_up(10, 10);
    rt.ensure_layout();
    assert_eq!(rt.windows().len(), 1, "dynamic Media Library window closes");
    assert!(!rt.button_is_active(ml_btn));
}

#[test]
fn host_can_open_and_close_dynamic_windows_and_query_content_rect() {
    let mut rt = runtime_with_wasabi(
        r#"<container id="main" name="Main" default_visible="1"><layout id="normal" w="200" h="40"/></container>"#,
        true,
    );
    rt.set_free_windows(true);

    let first = rt
        .open_dynamic_window("", "guid:{11111111-2222-3333-4444-555555555555}", "Lyrics")
        .expect("first dynamic window");
    let second = rt
        .open_dynamic_window("resizable_status", "", "Custom Panel")
        .expect("second dynamic window");
    assert_ne!(first, second);
    assert_eq!(rt.windows().len(), 3);

    let rect = rt.window_content_rect(first).expect("content rect");
    let win_rect = rt.window_rect(first);
    assert_eq!(
        rect,
        Rect::new(
            win_rect.left + 8,
            win_rect.top + 20,
            win_rect.width - 16,
            win_rect.height - 28,
        )
    );

    assert!(rt.close_window_by_id(first));
    assert_eq!(rt.windows().len(), 2);
    assert!(rt.window_content_rect(first).is_none());
    assert!(!rt.close_window_by_id(first), "already closed");
    assert!(rt.close_window_by_id(second));
    assert_eq!(rt.windows().len(), 1);
}

#[test]
fn dynamic_containers_respect_live_cap() {
    let mut rt = runtime_with_wasabi(
        r#"<container id="main" name="Main" default_visible="1"><layout id="normal" w="200" h="40"/></container>"#,
        false,
    );
    let mut opened = Vec::new();
    for i in 0..MAX_DYNAMIC_CONTAINERS {
        let win = rt
            .open_dynamic_window("modal", "", &format!("w{i}"))
            .expect("within cap");
        opened.push(win);
    }
    assert!(
        rt.open_dynamic_window("modal", "", "overflow").is_none(),
        "capped at MAX_DYNAMIC_CONTAINERS live instances"
    );
    assert!(rt.close_window_by_id(opened[0]));
    assert!(
        rt.open_dynamic_window("modal", "", "reclaimed").is_some(),
        "closing a dynamic window frees a slot"
    );
}

#[test]
fn window_content_identifies_ml_video_thinger_browser_and_skips_playlist_and_populated_buckets() {
    let mut rt = runtime(concat!(
        r#"<groupdef id="drawer.item" w="20" h="20" windowtype="custom.strip"/>"#,
        r#"<container id="main" name="Main" default_visible="1"><layout id="normal" w="200" h="40"/></container>"#,
        r#"<container id="video" name="Video" default_visible="1"><layout id="normal" w="200" h="120">"#,
        r#"<component id="vid" x="4" y="16" w="192" h="80" param="guid:{F0816D7B-FFFC-4343-80F2-E8199AA15CC3}"/>"#,
        r#"</layout></container>"#,
        r#"<container id="ml" name="Library" default_visible="1"><layout id="normal" w="200" h="120">"#,
        r#"<component id="lib" x="6" y="18" w="188" h="90" param="guid:ml"/>"#,
        r#"</layout></container>"#,
        r#"<container id="pl" name="Playlist" default_visible="1"><layout id="normal" w="200" h="120">"#,
        r#"<component id="plist" x="4" y="16" w="192" h="90" param="guid:pl"/>"#,
        r#"</layout></container>"#,
        r#"<container id="thinger" name="Thinger" default_visible="1"><layout id="normal" w="275" h="70">"#,
        r#"<componentbucket id="Component list" x="15" y="10" w="245" h="34"/>"#,
        r#"</layout></container>"#,
        r#"<container id="strip" name="Strip" default_visible="1"><layout id="normal" w="200" h="40">"#,
        r#"<componentbucket id="populated" wndtype="custom.strip" x="0" y="0" w="200" h="40"/>"#,
        r#"</layout></container>"#,
        r#"<container id="web" name="Browser" default_visible="1"><layout id="normal" w="300" h="200">"#,
        r#"<browser id="br" x="5" y="20" w="290" h="170"/>"#,
        r#"</layout></container>"#,
    ));
    rt.set_view_size(Some((800, 600)));
    rt.set_free_windows(true);
    rt.load();
    for id in ["video", "ml", "pl", "thinger", "strip", "web"] {
        assert!(rt.open_window(id), "open {id}");
    }
    rt.ensure_layout();

    let by_container = |rt: &mut SkinRuntime, id: &str| {
        rt.window_ids()
            .into_iter()
            .find(|&w| rt.window_info(w).container == id)
            .unwrap_or_else(|| panic!("window for container {id}"))
    };

    let vid_w = by_container(&mut rt, "video");
    let vid = rt.window_content(vid_w).expect("video content");
    assert_eq!(vid.tag, "component");
    assert_eq!(vid.kind, "video");
    assert_eq!(vid.guid, "f0816d7b-fffc-4343-80f2-e8199aa15cc3");
    assert_eq!(vid.rect.width, 192);
    assert_eq!(vid.rect.height, 80);

    let ml_w = by_container(&mut rt, "ml");
    let ml = rt.window_content(ml_w).expect("ml content");
    assert_eq!(ml.tag, "component");
    assert_eq!(ml.kind, "ml");
    assert_eq!(ml.guid, "6b0edf80-c9a5-11d3-9f26-00c04f39ffc6");

    let pl_w = by_container(&mut rt, "pl");
    assert!(
        rt.window_content(pl_w).is_none(),
        "built-in playlist view is drawn by walkit"
    );

    let thinger_w = by_container(&mut rt, "thinger");
    let thinger = rt.window_content(thinger_w).expect("thinger content");
    assert_eq!(thinger.tag, "componentbucket");
    assert_eq!(thinger.kind, "thinger");
    assert_eq!(thinger.guid, "");
    assert_eq!(thinger.rect.width, 245);
    assert_eq!(thinger.rect.height, 34);

    let strip_w = by_container(&mut rt, "strip");
    assert!(
        rt.window_content(strip_w).is_none(),
        "skin-populated componentbucket is drawn by walkit"
    );

    let web_w = by_container(&mut rt, "web");
    let web = rt.window_content(web_w).expect("browser content");
    assert_eq!(web.tag, "browser");
    assert_eq!(web.kind, "browser");
    assert_eq!(web.guid, "");
    assert_eq!(web.rect.width, 290);
    assert_eq!(web.rect.height, 170);
}

#[test]
fn window_contents_returns_all_visible_slots_and_skin_color_reads_named_colors() {
    let mut rt = runtime(concat!(
        r#"<elements><color id="wasabi.list.background" value="18,34,56"/>"#,
        r#"<color id="wasabi.list.text" value="220,230,240"/></elements>"#,
        r#"<container id="main" name="Main" default_visible="1"><layout id="normal" w="400" h="200">"#,
        r#"<component id="vid" x="0" y="0" w="180" h="120" param="guid:video"/>"#,
        r#"<component id="hidden" x="0" y="0" w="100" h="50" param="guid:avs" visible="0"/>"#,
        r#"<group id="collapsed" x="0" y="0" w="100" h="0">"#,
        r#"<component id="zero" x="0" y="0" w="100" h="50" param="guid:ml"/>"#,
        r#"</group>"#,
        r#"<browser id="br" x="200" y="10" w="190" h="180"/>"#,
        r#"</layout></container>"#,
    ));
    rt.set_view_size(Some((800, 600)));
    rt.load();
    rt.ensure_layout();

    let main = rt.main_window().expect("main window");
    let slots = rt.window_contents(main);
    assert_eq!(slots.len(), 2);
    assert_eq!(slots[0].kind, "video");
    assert_eq!(slots[0].rect, Rect::new(0, 0, 180, 120));
    assert_eq!(slots[1].kind, "browser");
    assert_eq!(slots[1].rect, Rect::new(200, 10, 190, 180));

    assert_eq!(
        rt.skin_color("wasabi.list.background"),
        Some(crate::draw::Rgb(0x12_22_38))
    );
    assert_eq!(
        rt.skin_color("wasabi.list.text"),
        Some(crate::draw::Rgb(0xDC_E6_F0))
    );
    assert_eq!(rt.skin_color("does.not.exist"), None);
}

#[test]
fn playlist_aliases_nested_maki_and_close() {
    let mut rt = runtime(r#"
        <container id="main"><layout id="normal" w="180" h="40">
          <togglebutton id="switch" x="0" y="0" w="32" h="20" action="toggle" param="GUID:PL"/>
        </layout></container>
        <container id="custom" default_visible="0"><layout id="normal" w="240" h="160">
          <group id="body" w="240" h="160"><WindowHolder hold="playlist" w="240" h="160"/></group>
        </layout></container>"#);
    rt.set_view_size(Some((800, 600)));
    rt.load();
    rt.ensure_layout();
    let button = rt.objects.iter().position(|o| o.base.id == "switch").unwrap();
    rt.systems.push(crate::maki::SystemObject {
        group: None, param: String::new(), script_id: "test".into(), started: true,
    });
    let sys = Handle::System(rt.systems.len() - 1);
    let guid = "GUID:{45F3F7C1-A6F3-4EE6-A15E-125E92FC3F8D}";
    for name in ["pl", "playlist", "PLEdit", guid] {
        rt.maki_call(sys, "showwindow", &[Value::str(name)]).unwrap();
        assert_eq!(rt.playlist_window(), rt.window_of("custom"));
        assert!(rt.button_is_active(button));
        assert!(rt.named_window_visible("guid:playlist"));
        rt.maki_call(sys, "hidenamedwindow", &[Value::str("pl")]).unwrap();
        assert!(!rt.button_is_active(button));
        assert_eq!(rt.windows().len(), 1);
    }
    rt.pointer_down(10, 10, 1);
    rt.pointer_up(10, 10);
    let id = rt.playlist_window().unwrap();
    assert!(rt.close_window_by_id(id));
    assert!(!rt.button_is_active(button));
}

#[test]
fn playlist_dynamic_rebind_and_fallback() {
    let main = r#"<container id="main"><layout id="normal" w="200" h="60"/></container>"#;
    let mut rt = runtime_with_wasabi(main, true);
    for _ in 0..2 {
        rt.toggle_playlist();
        let id = rt.playlist_window().unwrap();
        assert!(!rt.is_playlist_fallback(id));
        rt.close_window("playlist");
        assert!(rt.playlist_window().is_none());
    }
    let mut rt = super::runtime_with(main, SkinSetup { host_actions: true, ..SkinSetup::default() });
    rt.set_view_size(Some((800, 600)));
    rt.load();
    rt.toggle_playlist();
    let id = rt.playlist_window().unwrap();
    assert!(rt.is_playlist_fallback(id));
    rt.toggle_playlist();
    assert!(rt.playlist_window().is_none());
    rt.toggle_playlist();
    assert_eq!(rt.playlist_window(), Some(id));
}


/// Millennial-style PLEdit: its standard frame creates the content group in MAKI,
/// after another script's onScriptLoaded has already called GetContainer("PLEdit").
#[test]
fn playlist_getcontainer_resolves_declared_pledit_before_frame_content() {
    let mut rt = super::runtime_with(r#"
        <groupdef id="pledit.content.group">
          <WindowHolder id="holder" hold="guid:pl" x="0" y="5" w="2"
                        relatw="1" h="-10" relath="1"/>
        </groupdef>
        <container id="main"><layout id="normal" w="275" h="116"/></container>
        <container id="PLEdit" default_visible="1">
          <layout id="normalpl" w="275" h="116">
            <group id="frame" w="275" h="116"/>
          </layout>
          <layout id="shadepl" w="275" h="14"/>
        </container>"#, SkinSetup { host_actions: true, ..SkinSetup::default() });
    rt.set_view_size(Some((800, 600)));
    rt.load();
    let c = rt.container("pledit").unwrap();
    let layout = rt.containers[c].current.unwrap();
    rt.systems.push(crate::maki::SystemObject {
        group: None, param: String::new(), script_id: "early".into(), started: true,
    });
    let sys = Handle::System(rt.systems.len() - 1);
    // No PlaylistView has been attached yet.
    assert!(!rt.playlist_windows.contains(&c));
    assert_eq!(rt.maki_call(sys, "getcontainer", &[Value::str("PLEdit")])
        .unwrap().as_object(), Some(Handle::Container(c)));
    assert!(rt.playlist_fallback.is_none());

    // Simulate the standard frame's later newGroup/init call and startup indexing.
    let frame = rt.find_object(layout, "frame").unwrap();
    let group = rt.instantiate_group("pledit.content.group").unwrap();
    rt.init_into(group, frame);
    assert!(rt.playlist_windows.contains(&c), "late content is indexed on attachment");
    rt.toggle_playlist();
    let id = rt.playlist_window().unwrap();
    assert_eq!(id, rt.window_id_of(layout));
    assert!(!rt.is_playlist_fallback(id));
    rt.toggle_playlist();
    assert!(rt.playlist_window().is_none());
    rt.toggle_playlist();
    assert_eq!(rt.playlist_window(), Some(id));
}

#[test]
fn late_native_playlist_wins_over_an_already_indexed_fallback() {
    let mut rt = super::runtime_with(r#"
        <groupdef id="content"><WindowHolder hold="guid:pl" w="200" h="90"/></groupdef>
        <container id="main"><layout id="normal" w="275" h="60"/></container>
        <container id="pledit" default_visible="0"><layout id="normalpl" w="275" h="116">
            <group id="frame" w="275" h="116"/>
        </layout></container>"#, SkinSetup { host_actions: true, ..SkinSetup::default() });
    rt.set_view_size(Some((800, 600)));
    rt.load();
    rt.toggle_playlist();
    let fallback = rt.playlist_window().unwrap();
    assert!(rt.is_playlist_fallback(fallback));

    let c = rt.container("pledit").unwrap();
    let layout = rt.containers[c].current.unwrap();
    let frame = rt.find_object(layout, "frame").unwrap();
    let group = rt.instantiate_group("content").unwrap();
    rt.init_into(group, frame);
    assert!(rt.playlist_windows.contains(&c), "late content is indexed on attachment");
    rt.toggle_playlist();
    assert_eq!(rt.playlist_window(), Some(rt.window_id_of(layout)));
    assert!(!rt.window_ids().contains(&fallback));
}

#[test]
fn missing_wasabi_frame_keeps_the_declared_playlist_window() {
    let mut rt = super::runtime_with(r#"
        <groupdef id="pledit.content.group">
            <component id="tracks" param="guid:pl" w="0" h="0" relatw="1" relath="1"/>
        </groupdef>
        <container id="main"><layout id="normal" w="200" h="80"/></container>
        <container id="pledit" default_visible="0"><layout id="normal" w="275" h="154">
            <Wasabi:StandardFrame:Status w="0" h="0" relatw="1" relath="1"
                content="pledit.content.group"/>
        </layout></container>"#, SkinSetup { host_actions: true, ..SkinSetup::default() });
    rt.set_view_size(Some((800, 600)));
    rt.set_free_windows(true);
    rt.load();
    rt.toggle_playlist();
    rt.ensure_layout();
    let id = rt.playlist_window().expect("native container with compatibility frame");
    assert_eq!(rt.window_info(id).container, "pledit");
    assert!(!rt.is_playlist_fallback(id));
    let rect = rt.object_info("tracks").unwrap().rect;
    assert_eq!((rect.width, rect.height), (267, 122));
    assert!(rt.close_window_by_id(id));
    rt.toggle_playlist();
    assert_eq!(rt.playlist_window(), Some(id));
}

#[test]
fn hidden_standard_frame_receives_content_before_fallback() {
    let mut rt = super::runtime_with(r#"
        <groupdef id="frame" xuitag="Wasabi:StandardFrame:Status"
            behavior="standardframe" contentrect="10,20,-20,-30"/>
        <groupdef id="pledit.content.group">
            <component id="tracks" param="guid:pl" w="0" h="0" relatw="1" relath="1"/>
        </groupdef>
        <container id="main"><layout id="normal" w="200" h="80"/></container>
        <container id="pledit" default_visible="0"><layout id="normal" w="300" h="180">
            <Wasabi:StandardFrame:Status w="0" h="0" relatw="1" relath="1"
                content="pledit.content.group"/>
        </layout></container>"#, SkinSetup { host_actions: true, ..SkinSetup::default() });
    rt.set_view_size(Some((800, 600)));
    rt.set_free_windows(true);
    rt.load();
    rt.toggle_playlist();
    rt.ensure_layout();
    let id = rt.playlist_window().expect("hidden frame content");
    assert_eq!(rt.window_info(id).container, "pledit");
    assert!(!rt.is_playlist_fallback(id));
    let rect = rt.object_info("tracks").unwrap().rect;
    assert_eq!((rect.width, rect.height), (280, 150));
}

#[test]
fn a_skin_shared_frame_is_reused_without_a_playlist_container_or_external_base() {
    let mut rt = super::runtime_with(r#"
        <groupdef id="wasabi.standardframe.statusbar" xuitag="Wasabi:StandardFrame:Status"
            behavior="standardframe" contentrect="20,38,-40,-84">
            <button id="skin.frame.close" action="close" x="-20" relatx="1" w="20" h="20"/>
        </groupdef>
        <container id="main"><layout id="normal" w="200" h="80">
            <togglebutton id="pl" action="TOGGLE" param="guid:pl" w="30" h="20"/>
        </layout></container>"#, SkinSetup { host_actions: true, ..SkinSetup::default() });
    rt.set_view_size(Some((800, 600)));
    rt.set_free_windows(true);
    rt.load();
    rt.pointer_down(10, 10, 1);
    rt.pointer_up(10, 10);
    rt.ensure_layout();
    let id = rt.playlist_window().expect("shared-frame playlist");
    assert_eq!(rt.window_info(id).container, "walkit.themed.playlist");
    assert!(!rt.is_playlist_fallback(id));
    assert!(rt.object_info("skin.frame.close").is_some());
    let rect = rt.object_info("list").unwrap().rect;
    assert_eq!((rect.width, rect.height), (380, 216));
    rt.toggle_playlist();
    assert!(rt.playlist_window().is_none());
    rt.toggle_playlist();
    assert_eq!(rt.playlist_window(), Some(id));
    assert_eq!(rt.containers.iter().filter(|c| c.id == "walkit.themed.playlist").count(), 1);
}

#[test]
fn legacy_playlist_colors_override_generic_list_colors() {
    let mut rt = runtime(r#"
        <elements>
            <color id="studio.list.text" value="0,248,248"/>
            <color id="pledit.text" value="0,128,255"/>
            <color id="pledit.text.current" value="248,248,248"/>
            <color id="studio.list.item.selected.fg" value="255,255,255"/>
            <color id="studio.list.item.selected" value="0,0,64"/>
        </elements>
        <container id="main"><layout id="normal" w="200" h="80"/></container>"#);
    rt.load();
    use crate::draw::Rgb;
    assert_eq!(rt.playlist_row_colors(),
        (Rgb(0x0080FF), Some(Rgb(0xF8F8F8)), Rgb(0xFFFFFF), Rgb(0x000040)));
}

#[test]
fn a_dynamic_template_with_deferred_frame_content_precedes_generic_fallback() {
    let mut rt = super::runtime_with(r#"
        <groupdef id="frame" xuitag="Wasabi:StandardFrame:Status"
            behavior="standardframe" contentrect="5,20,-10,-28"/>
        <groupdef id="component.content.group">
            <WindowHolder id="tracks" hold="@all@" w="0" h="0" relatw="1" relath="1"/>
        </groupdef>
        <container id="main"><layout id="normal" w="200" h="80"/></container>
        <container id="resizable_status" dynamic="1" hold="@all@" default_visible="0">
            <layout id="normal" w="300" h="180">
                <Wasabi:StandardFrame:Status w="0" h="0" relatw="1" relath="1"
                    content="component.content.group"/>
            </layout>
        </container>"#, SkinSetup { host_actions: true, ..SkinSetup::default() });
    rt.set_view_size(Some((800, 600)));
    rt.set_free_windows(true);
    rt.load();
    rt.toggle_playlist();
    rt.ensure_layout();
    let id = rt.playlist_window().expect("template's late-bound holder");
    assert_eq!(rt.window_info(id).container, "resizable_status");
    assert!(!rt.is_playlist_fallback(id));
    assert!(rt.playlist_fallback.is_none());
    assert!(rt.close_window_by_id(id));
    rt.toggle_playlist();
    assert!(rt.playlist_window().is_some());
}

// Desktop zoom: drawing and mouse input use the engine's screen coordinates,
// while MAKI and the layout keep the skin's original logical dimensions.
#[test]
fn linked_zoom_scales_drawing_clicks_and_docked_playlist() {
    use crate::draw::DrawCmd;
    use crate::player::Status;
    let mut rt = super::runtime_with(r#"
        <container id="main" default_visible="1">
            <layout id="normal" w="200" h="80">
                <rect id="fill" x="0" y="0" w="200" h="80" color="10,20,30" filled="1"/>
                <button id="play" action="PLAY" x="30" y="10" w="20" h="15" rectrgn="1"/>
            </layout>
        </container>
        <container id="pledit" default_visible="0">
            <layout id="normal" w="200" h="100">
                <component param="guid:pl" w="0" h="0" relatw="1" relath="1"/>
            </layout>
        </container>"#, SkinSetup { host_actions: true, ..SkinSetup::default() });
    rt.set_view_size(Some((1200, 800)));
    rt.load();
    assert!(rt.open_window("pledit"));
    rt.set_free_windows(true);
    rt.ensure_layout();
    let main = rt.main_window().unwrap();
    let pl = rt.playlist_window().unwrap();
    let mr = rt.window_rect(main);
    let pr = rt.window_rect(pl);
    assert_eq!(pr.top, mr.bottom());
    assert_eq!(rt.linked_window_scale(), None);
    rt.draw_windows_owned();
    assert!(rt.set_linked_window_scale(1.5));
    rt.ensure_layout();
    let r = rt.window_rect(main);
    let p = rt.window_rect(pl);
    assert_eq!((r.width, r.height), (300, 120));
    assert_eq!((p.width, p.height), (300, 150));
    assert_eq!(p.top, r.bottom(), "docked playlist follows player");
    assert_eq!(rt.window_size(main), (200, 80), "logical layout unchanged");
    assert_eq!(rt.window_scale("pledit"), 1.5);
    let drawings = rt.draw_changed_windows();
    let (_, main_drawing) = drawings.iter().find(|(id, _)| *id == main).unwrap();
    assert!(main_drawing.cmds.iter().any(|cmd| matches!(cmd,
        DrawCmd::Fill { rect, .. } if *rect == Rect::new(0, 0, 300, 120))));
    rt.pointer_down_in(main, 60, 20, 1);
    rt.pointer_up_in(main, 60, 20);
    assert_eq!(rt.player.status(), Status::Playing, "scaled click reaches Play");
    assert!(rt.set_linked_window_scale(1.0));
    rt.ensure_layout();
    assert_eq!(rt.window_rect(main).width, 200);
    assert_eq!(rt.window_rect(pl).width, 200);
    assert_eq!(rt.window_rect(pl).top, rt.window_rect(main).bottom());
}

#[test]
fn linked_zoom_applies_to_late_playlist_and_dynamic_windows_but_not_notifier() {
    let mut rt = super::runtime_with(r#"
        <container id="main"><layout id="normal" w="200" h="80"/></container>
        <container id="hidden" default_visible="0"><layout id="normal" w="120" h="60"/></container>
        <container id="floating" dynamic="1"><layout id="normal" w="160" h="80"/></container>
        <container id="notifier" dynamic="1"><layout id="normal" w="160" h="80"/></container>
    "#, SkinSetup { host_actions: true, ..SkinSetup::default() });
    rt.set_view_size(Some((1400, 900)));
    rt.set_free_windows(true);
    rt.load();
    assert!(rt.set_linked_window_scale(1.25));
    assert!(rt.open_window("hidden"));
    rt.ensure_layout();
    let hidden = rt.window_of("hidden").unwrap();
    assert_eq!(rt.window_rect(hidden).width, 150);
    let floating = rt.open_dynamic_window("floating", "", "Floating").unwrap();
    assert_eq!(rt.window_rect(floating).width, 200);
    let notify = rt.open_dynamic_window("notifier", "", "Notice").unwrap();
    assert_eq!(rt.window_rect(notify).width, 160);
    rt.toggle_playlist();
    rt.ensure_layout();
    let pl = rt.playlist_window().unwrap();
    assert!(rt.is_playlist_fallback(pl));
    assert_eq!(rt.window_rect(pl).width, 525);
    assert_eq!(rt.window_rect(pl).height, 375);
    // A skin's own SetScale changes the linked playback windows, not its popup.
    assert!(rt.set_window_scale("main", 2.0));
    rt.ensure_layout();
    assert_eq!(rt.linked_window_scale(), Some(2.0));
    assert_eq!(rt.window_rect(floating).width, 320);
    assert_eq!(rt.window_rect(notify).width, 160);
    assert_eq!(rt.window_rect(pl).width, 840);
}

#[test]
fn linked_zoom_rejects_oversized_surface_without_changing_previous_scale() {
    let mut rt = runtime(r#"
        <container id="main"><layout id="normal" w="1500" h="200"/></container>
    "#);
    rt.set_view_size(Some((1920, 1080)));
    rt.set_free_windows(true);
    rt.load();
    assert!(rt.set_linked_window_scale(1.5));
    assert!(!rt.set_linked_window_scale(3.0));
    assert!(!rt.set_linked_window_scale(f32::NAN));
    assert_eq!(rt.linked_window_scale(), Some(1.5));
    let main = rt.main_window().unwrap();
    assert_eq!(rt.window_rect(main).width, 2250);
    assert!(rt.set_linked_window_scale(1.0));
    assert_eq!(rt.window_rect(main).width, 1500);
}
