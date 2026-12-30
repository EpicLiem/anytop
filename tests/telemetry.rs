use anytop::{
    Dashboard, Theme, Update,
    data::{Content, HISTORY, MAX_PANELS, Store},
};
#[test]
fn themes_and_btop_color_formats() {
    assert!(Theme::names().len() >= 42);
    for name in Theme::names() {
        Theme::load(name).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    let theme = Theme::parse(
        "custom",
        "theme[main_bg]=\"\"\ntheme[main_fg]=\"#ab\"\ntheme[cpu_box]=\"12 24 36\"",
    )
    .unwrap();
    assert_eq!(theme.color("main_bg"), ratatui::style::Color::Reset);
    assert_eq!(
        theme.color("main_fg"),
        ratatui::style::Color::Rgb(171, 171, 171)
    );
    assert!(Theme::parse("bad", "theme[main_bg]=\"#xyzxyz\"").is_err());
}
#[test]
fn histories_and_panel_counts_are_bounded_and_removable() {
    let mut store = Store::default();
    for n in 0..1000 {
        store
            .apply(Update::Metric {
                id: "loss".into(),
                value: n as f64,
                unit: "".into(),
            })
            .unwrap();
    }
    match &store.panels["loss"] {
        Content::Metric { history, .. } => {
            assert_eq!(history.len(), HISTORY);
            assert_eq!(history.front(), Some(&760.0));
        }
        _ => panic!(),
    }
    for n in 1..MAX_PANELS {
        store
            .apply(Update::Log {
                id: n.to_string(),
                message: "hello\x1b[2J".into(),
            })
            .unwrap();
    }
    assert!(
        store
            .apply(Update::Log {
                id: "overflow".into(),
                message: "".into()
            })
            .is_err()
    );
    store.apply(Update::Remove { id: "loss".into() }).unwrap();
    assert!(!store.panels.contains_key("loss"));
    store
        .apply(Update::Log {
            id: "replacement".into(),
            message: "".into(),
        })
        .unwrap();
}
#[test]
fn bad_telemetry_is_rejected_before_enqueueing() {
    let handle = Dashboard::new().handle();
    assert_eq!(
        handle.metric("x", f64::NAN, "").unwrap_err().kind(),
        std::io::ErrorKind::InvalidInput
    );
    assert!(
        Update::Table {
            id: "x".into(),
            columns: vec!["a".into()],
            rows: vec![vec![]],
            meters: vec![],
        }
        .validate()
        .is_err()
    );
    let bad_meter = r#"{"type":"table","id":"x","columns":["a"],"rows":[["1%"]],"meters":[1]}"#;
    assert!(
        serde_json::from_str::<Update>(bad_meter)
            .unwrap()
            .validate()
            .is_err()
    );
    assert!(
        serde_json::from_str::<Update>(r#"{"type":"status","id":"x","state":"y","level":"loud"}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<Update>(r#"{"type":"metric","id":"x","value":2,"typo":3}"#).is_err()
    );
}
#[test]
fn queue_is_nonblocking_and_iterator_keeps_items() {
    let app = Dashboard::new();
    let handle = app.handle();
    assert_eq!(
        handle.track("items", 0..4).collect::<Vec<_>>(),
        vec![0, 1, 2, 3]
    );
    for _ in 0..1100 {
        if let Err(e) = handle.metric("x", 1.0, "") {
            assert_eq!(e.kind(), std::io::ErrorKind::WouldBlock);
            return;
        }
    }
    panic!("queue did not enforce its capacity");
}
#[test]
fn replacing_panel_type_and_progress_restart_are_supported() {
    let mut store = Store::default();
    store
        .apply(Update::Log {
            id: "job".into(),
            message: "one".into(),
        })
        .unwrap();
    store
        .apply(Update::Progress {
            id: "job".into(),
            current: 10,
            total: 100,
            message: "".into(),
        })
        .unwrap();
    store
        .apply(Update::Progress {
            id: "job".into(),
            current: 2,
            total: 100,
            message: "".into(),
        })
        .unwrap();
    assert!(matches!(
        store.panels["job"],
        Content::Progress { initial: 2, .. }
    ));
}

#[test]
fn imports_btop_appearance_settings_and_rejects_bad_values() {
    let config=anytop::AnyTopConfig::parse("color_theme = \"Default\"\nshown_boxes = \"cpu mem proc\"\nupdate_ms = 500\nrounded_corners = False\ncpu_bottom = True\ngraph_symbol = \"block\"\nproc_mem_bytes = False\nio_mode = True\nunknown_setting = True").unwrap();
    assert_eq!(config.theme.as_deref(), Some("default"));
    assert_eq!(config.interval_ms, Some(500));
    assert_eq!(config.panels, Some([true, true, false, true, true, false]));
    assert!(!config.appearance.rounded_corners);
    assert!(config.appearance.cpu_bottom);
    assert!(config.appearance.io_mode);
    assert_eq!(config.unsupported, vec!["unknown_setting"]);
    for invalid in [
        "update_ms = 1",
        "rounded_corners = maybe",
        "graph_symbol = \"emoji\"",
        "shown_boxes = \"oops\"",
        "clock_format = \"%Q\"",
        "cpu_graph_upper = \"unsupported\"",
    ] {
        assert!(anytop::AnyTopConfig::parse(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn theme_gradients_follow_btop_integer_interpolation() {
    let theme = Theme::parse(
        "gradient",
        "theme[cpu_start]=\"#000000\"\ntheme[cpu_mid]=\"\"\ntheme[cpu_end]=\"#ffffff\"",
    )
    .unwrap();
    assert_eq!(
        theme.gradient("cpu", 0.5),
        ratatui::style::Color::Rgb(127, 127, 127)
    );
    assert_eq!(
        Theme::load("Default").unwrap().colors,
        Theme::load("default.theme").unwrap().colors
    );
}
