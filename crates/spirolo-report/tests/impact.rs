//! The views of `spirolo impact` and `spirolo impact --hotspots`, on impacts and hotspot
//! rankings built here.

use spirolo_model::{Diagnostic, Model, Severity};
use spirolo_rules::{Hotspot, Hotspots, Impact, Selected};

fn selected(rank: usize, file: &str, distance: Option<u32>) -> Selected {
    Selected {
        rank,
        file: file.to_owned(),
        distance,
        paired: false,
        last_failed: false,
        median_ms: None,
    }
}

/// Three changed files: a test file, selected itself; a source that selects its paired test
/// file, which failed last and has a median, and a test file two imports away; and a source
/// no test file reaches.
fn impact() -> Impact {
    Impact {
        changed: vec![
            "src/cart.test.ts".to_owned(),
            "src/legacy.ts".to_owned(),
            "src/price.ts".to_owned(),
        ],
        selected: vec![
            selected(1, "src/cart.test.ts", Some(0)),
            Selected {
                paired: true,
                last_failed: true,
                median_ms: Some(40),
                ..selected(2, "src/price.test.ts", Some(1))
            },
            selected(3, "e2e/checkout.test.ts", Some(2)),
        ],
        unreached: vec!["src/legacy.ts".to_owned()],
        diagnostics: vec![Diagnostic {
            code: "impact_path_unknown".to_owned(),
            severity: Severity::Warning,
            file: Some("src/gone.ts".to_owned()),
            span: None,
            message: "changed path \"src/gone.ts\" is not a module the model read".to_owned(),
        }],
    }
}

#[test]
fn the_impact_view_lists_each_selected_file_with_its_rank_and_evidence() {
    assert_eq!(
        spirolo_report::render_impact_human(&impact(), &Model::default()),
        "3 test files selected for 3 changed files\n\
         1  src/cart.test.ts      changed\n\
         2  src/price.test.ts     paired, last-failed, imports 1, median 40 ms\n\
         3  e2e/checkout.test.ts  imports 2\n\
         unreached (no test file reaches them):\n  src/legacy.ts\n\
         warning: changed path \"src/gone.ts\" is not a module the model read (impact_path_unknown)\n"
    );
}

#[test]
fn the_impact_view_counts_one_file_in_the_singular() {
    let impact = Impact {
        changed: vec!["src/cart.test.ts".to_owned()],
        selected: vec![selected(1, "src/cart.test.ts", Some(0))],
        ..Impact::default()
    };
    assert_eq!(
        spirolo_report::render_impact_human(&impact, &Model::default()),
        "1 test file selected for 1 changed file\n1  src/cart.test.ts  changed\n"
    );
}

#[test]
fn the_impact_document_carries_every_selected_file_in_rank_order_with_sorted_keys() {
    assert_eq!(
        spirolo_report::impact_to_json(&impact(), &Model::default()),
        r#"{
  "changed": [
    "src/cart.test.ts",
    "src/legacy.ts",
    "src/price.ts"
  ],
  "diagnostics": [
    {
      "code": "impact_path_unknown",
      "file": "src/gone.ts",
      "message": "changed path \"src/gone.ts\" is not a module the model read",
      "severity": "warning",
      "span": null
    }
  ],
  "selected": [
    {
      "distance": 0,
      "file": "src/cart.test.ts",
      "last_failed": false,
      "median_ms": null,
      "paired": false,
      "rank": 1
    },
    {
      "distance": 1,
      "file": "src/price.test.ts",
      "last_failed": true,
      "median_ms": 40,
      "paired": true,
      "rank": 2
    },
    {
      "distance": 2,
      "file": "e2e/checkout.test.ts",
      "last_failed": false,
      "median_ms": null,
      "paired": false,
      "rank": 3
    }
  ],
  "unreached": [
    "src/legacy.ts"
  ]
}
"#
    );
}

#[test]
fn the_print_view_is_the_selected_paths_on_one_line_or_nothing() {
    let model = Model::default();
    assert_eq!(
        spirolo_report::render_impact_print(&impact(), &model),
        (
            "src/cart.test.ts src/price.test.ts e2e/checkout.test.ts\n".to_owned(),
            String::new()
        )
    );
    assert_eq!(
        spirolo_report::render_impact_print(&Impact::default(), &model),
        (String::new(), String::new())
    );
}

fn hotspot(file: &str, churn: u32, complexity: u32, weakness: f64) -> Hotspot {
    Hotspot {
        file: file.to_owned(),
        churn: churn.into(),
        churn_known: true,
        complexity,
        weakness,
        referenced: None,
        score: f64::from(churn * complexity) * weakness,
    }
}

#[test]
fn the_hotspots_document_rounds_weakness_and_score_to_two_decimals() {
    // 3 × 4 × 0.4567 = 5.4804, which rounds down to 5.48; 0.4567 rounds up to 0.46.
    // 2 × 3 × 0.3333 = 1.9998, which rounds up to 2; 0.3333 rounds down to 0.33.
    let hotspots = Hotspots {
        hotspots: vec![
            hotspot("src/price.ts", 3, 4, 0.4567),
            hotspot("src/cart.ts", 2, 3, 0.3333),
        ],
        diagnostics: Vec::new(),
    };
    assert_eq!(
        spirolo_report::hotspots_to_json(&hotspots),
        r#"{
  "diagnostics": [],
  "hotspots": [
    {
      "churn": 3,
      "complexity": 4,
      "file": "src/price.ts",
      "rank": 1,
      "score": 5.48,
      "weakness": 0.46
    },
    {
      "churn": 2,
      "complexity": 3,
      "file": "src/cart.ts",
      "rank": 2,
      "score": 2.0,
      "weakness": 0.33
    }
  ]
}
"#
    );
}

#[test]
fn the_hotspots_view_lists_each_module_with_its_product_then_what_the_ranking_guessed() {
    // With no churn input read, every module's churn counts as 1 and the ranking says so.
    let note = spirolo_rules::churn_missing(&spirolo_model::Model::default()).unwrap();
    let hotspots = Hotspots {
        hotspots: vec![
            Hotspot {
                churn_known: false,
                ..hotspot("src/price.ts", 1, 6, 0.75)
            },
            Hotspot {
                churn_known: false,
                ..hotspot("src/cart.ts", 1, 3, 0.5)
            },
        ],
        diagnostics: vec![note.clone()],
    };
    assert_eq!(
        spirolo_report::render_hotspots_human(&hotspots),
        format!(
            "2 hotspots (score = churn × complexity × weakness)\n\
             1  src/price.ts  4.50 = 1 × 6 × 0.75\n\
             2  src/cart.ts   1.50 = 1 × 3 × 0.50\n\
             note: {} (untested_hotspot_no_churn)\n",
            note.message
        )
    );
}
