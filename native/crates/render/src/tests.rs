use std::{cell::Cell, time::Instant};

use serde_json::Value;

use super::*;

#[test]
fn diagrams_keep_logical_dimensions_when_physical_density_doubles() {
    let renderer = Renderer::new();
    for theme in [Theme::Light, Theme::Sepia, Theme::Dark] {
        let check = |normal: RenderedImage, detailed: RenderedImage| {
            assert_eq!(
                (normal.logical_width, normal.logical_height),
                (detailed.logical_width, detailed.logical_height)
            );
            assert!((2 * normal.width).abs_diff(detailed.width) <= 1);
            assert!((2 * normal.height).abs_diff(detailed.height) <= 1);
            assert!(detailed.rgba.chunks_exact(4).any(|pixel| pixel[3] == 255));
        };
        let math = r"\int_0^1 x^2\,dx = \frac13";
        check(
            renderer.render_math(math, true, theme).unwrap(),
            renderer
                .render_math_at_scale(math, true, theme, 2.0)
                .unwrap(),
        );
        let graph = "flowchart LR\n  A[采集] --> B[检查]";
        let normal = renderer.render_mermaid(graph, theme).unwrap();
        assert_eq!(
            normal.rgba[3], 0,
            "host paper must be visible around the diagram"
        );
        check(
            normal,
            renderer.render_mermaid_at_scale(graph, theme, 2.0).unwrap(),
        );
    }
}

#[test]
fn mermaid_11_16_1_renders_each_registered_diagram() {
    let diagrams = [
        (
            "architecture",
            "architecture-beta\n service api(server)[API]\n service db(database)[Data]\n api:R -- L:db",
        ),
        ("block", "block-beta\n A[\"First\"] B[\"Second\"]\n A --> B"),
        (
            "c4",
            "C4Context\n Person(user, \"Reader\")\n System(note, \"Notebook\")\n Rel(user, note, \"opens\")",
        ),
        ("class", "classDiagram\n Document <|-- Note"),
        ("classDiagram", "classDiagram-v2\n Document <|-- Note"),
        (
            "cynefin",
            "cynefin-beta\n title Decision making\n clear\n  \"Use checklist\"\n complex\n  \"Run experiment\"",
        ),
        ("er", "erDiagram\n FOLDER ||--o{ NOTE : contains"),
        (
            "eventmodeling",
            "eventmodeling\n tf 01 cmd Notes.Create\n tf 02 evt Note.Created ->> 01",
        ),
        (
            "flowchart",
            "%%{init: {\"flowchart\": {\"defaultRenderer\": \"dagre-d3\"}}}%%\n graph LR\n A[Draft] --> B[Publish]",
        ),
        (
            "flowchart-elk",
            "flowchart-elk LR\n A[Draft] --> B[Publish]",
        ),
        ("flowchart-v2", "flowchart LR\n A[Draft] --> B[Publish]"),
        (
            "gantt",
            "gantt\n dateFormat YYYY-MM-DD\n section Release\n Draft :a1, 2025-01-01, 2d\n Review :after a1, 2d",
        ),
        (
            "gitGraph",
            "gitGraph\n commit\n branch draft\n commit\n checkout main\n merge draft",
        ),
        ("info", "info"),
        (
            "ishikawa",
            "ishikawa-beta\n    Late delivery\n    Process\n        Long review\n    Resources\n        Missing tools",
        ),
        (
            "journey",
            "journey\n title Reading\n section Start\n  Open notebook: 5: Reader\n  Read note: 4: Reader",
        ),
        (
            "kanban",
            "kanban\n todo[To do]\n  t1[Draft]\n done[Done]\n  t2[Outline]",
        ),
        (
            "mindmap",
            "mindmap\n root((Notebook))\n  Draft\n   Outline\n  Final",
        ),
        (
            "packet",
            "packet-beta\n 0-3: \"Version\"\n 4-15: \"Length\"",
        ),
        (
            "pie",
            "pie showData\n title Work\n \"Draft\": 5\n \"Review\": 3",
        ),
        (
            "quadrantChart",
            "quadrantChart\n x-axis Low effort --> High effort\n y-axis Low value --> High value\n Draft: [0.3, 0.8]",
        ),
        (
            "radar",
            "radar-beta\n axis Latency, Memory, Quality\n curve Alpha {3,4,2}",
        ),
        (
            "railroad",
            "railroad-beta\n rule = sequence(terminal(\"read\"), optional(nonterminal(\"note\"))) ;",
        ),
        (
            "railroadAbnf",
            "railroad-abnf-beta\n rule = 1*2\"read\" / \"write\" ;",
        ),
        (
            "railroadEbnf",
            "railroad-ebnf-beta\n rule ::= \"read\" | \"write\" ;",
        ),
        (
            "railroadPeg",
            "railroad-peg-beta\n rule <- \"read\" / \"write\" ;",
        ),
        (
            "requirement",
            "requirementDiagram\n requirement draft {\n id: 1\n text: Save draft\n risk: high\n }\n element app {\n type: system\n }\n app - satisfies -> draft",
        ),
        ("sankey", "sankey-beta\n Inbox,Draft,5\n Draft,Published,3"),
        (
            "sequence",
            "sequenceDiagram\n Reader->>Notebook: Open note\n Notebook-->>Reader: Contents",
        ),
        (
            "state",
            "%%{init: {\"state\": {\"defaultRenderer\": \"dagre-d3\"}}}%%\n stateDiagram\n [*] --> Draft\n Draft --> Complete",
        ),
        (
            "stateDiagram",
            "stateDiagram-v2\n [*] --> Draft\n Draft --> Complete",
        ),
        (
            "swimlane",
            "swimlane-beta LR\n subgraph Author\n  A[Draft]\n end\n subgraph Editor\n  B[Review]\n end\n A --> B",
        ),
        (
            "timeline",
            "timeline\n title Release\n 2025 : Launch\n 2026 : Update",
        ),
        (
            "treeView",
            "treeView-beta\n \"Notebook\"\n  \"Drafts\"\n   \"Article\"",
        ),
        (
            "treemap",
            "treemap-beta\n \"Notebook\"\n  \"Notes\": 8\n  \"Drafts\": 3",
        ),
        (
            "venn",
            "venn-beta\n set Draft:10\n set Review:8\n union Draft,Review:3",
        ),
        (
            "wardley",
            "wardley-beta\n title Reading\n anchor Reader [0.95, 0.65]\n component Note [0.75, 0.50]\n Reader -> Note",
        ),
        (
            "xychart",
            "xychart-beta\n x-axis [draft, review, publish]\n bar [1, 3, 8]",
        ),
    ];
    let renderer = Renderer::new();
    let started = Instant::now();
    let mut failures = Vec::new();
    for (expected, source) in diagrams {
        match renderer.render_mermaid(source, Theme::Light) {
            Ok(image) if has_ink(&image) => {
                let detected = renderer
                    .mermaid_renderer(Theme::Light, None, false)
                    .parse_metadata_sync(source)
                    .unwrap();
                if detected.diagram_type != expected {
                    failures.push(format!("{expected}: detected {}", detected.diagram_type));
                }
            }
            Ok(_) => failures.push(format!("{expected}: empty image")),
            Err(error) => failures.push(format!("{expected}: {error}")),
        }
    }
    eprintln!(
        "Mermaid: {} samples in {:?}",
        diagrams.len(),
        started.elapsed()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn math_renders_existing_academic_corpus() {
    let fixtures: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../test/fixtures/math/academic-math.json"
    ))
    .unwrap();
    let renderer = Renderer::new();
    let started = Instant::now();
    let mut failures = Vec::new();
    let mut rendered = 0;
    for fixture in fixtures {
        if fixture["supported"] != true {
            continue;
        }
        let source = fixture["latex"].as_str().unwrap();
        for display in [false, true] {
            if !display && fixture["displayOnly"] == true {
                continue;
            }
            rendered += 1;
            match renderer.render_math(source, display, Theme::Light) {
                Ok(image) if has_ink(&image) => {}
                Ok(_) => failures.push(format!("{} display={display}: empty image", fixture["id"])),
                Err(error) => {
                    failures.push(format!("{} display={display}: {error}", fixture["id"]))
                }
            }
        }
    }
    eprintln!("Math: {rendered} samples in {:?}", started.elapsed());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn render_preserves_theme_and_recovers_after_input_errors() {
    let renderer = Renderer::new();
    let math = r"\frac{1}{2} + \textcolor{red}{x}";
    let diagram = "flowchart LR\n A[草稿] --> B[完成]";
    assert!(renderer.render_mermaid("plain text", Theme::Light).is_err());
    assert!(
        renderer
            .render_mermaid("---\nflowchart LR\nA --> B", Theme::Light)
            .is_err()
    );
    assert!(
        renderer
            .render_math(r"\unknowncommand{x}", true, Theme::Dark)
            .is_err()
    );
    assert!(matches!(
        renderer.render_math(&"{".repeat(65), false, Theme::Sepia),
        Err(RenderError::Limit(_))
    ));
    let results = std::thread::scope(|scope| {
        [Theme::Light, Theme::Dark, Theme::Sepia]
            .map(|theme| {
                let renderer = &renderer;
                scope.spawn(move || {
                    let formula = renderer.render_math(math, true, theme).unwrap();
                    let diagram = renderer.render_mermaid(diagram, theme).unwrap();
                    assert!(has_ink(&formula) && has_ink(&diagram));
                    (formula.rgba, diagram.rgba)
                })
            })
            .map(|worker| worker.join().unwrap())
    });
    for [left, right] in [[0, 1], [1, 2], [2, 0]] {
        assert_ne!(results[left].0, results[right].0, "math themes");
        assert_ne!(results[left].1, results[right].1, "Mermaid themes");
    }
}

fn has_ink(image: &RenderedImage) -> bool {
    image.width > 0
        && image.height > 0
        && image.rgba.len() == (image.width * image.height * 4) as usize
        && image.rgba.chunks_exact(4).any(|pixel| pixel[3] > 0)
}

#[test]
fn cancelled_previews_release_work_at_stage_boundaries() {
    let renderer = Renderer::new();
    for _ in 0..512 {
        assert!(matches!(
            renderer.render_mermaid_cancellable("flowchart LR\nA --> B", Theme::Dark, || true),
            Err(RenderError::Cancelled)
        ));
    }
    assert!(!renderer.has_mermaid(Theme::Dark));

    for i in 0..128 {
        let probes = Cell::new(0);
        assert!(matches!(
            renderer.render_mermaid_cancellable(
                &format!("flowchart LR\nA[Draft {i}] --> B"),
                Theme::Light,
                || {
                    let seen = probes.replace(probes.get() + 1);
                    seen == 2 // after semantic preparation, before diagram layout
                }
            ),
            Err(RenderError::Cancelled)
        ));
        let probes = Cell::new(0);
        assert!(matches!(
            renderer.render_math_cancellable(&format!("x_{{{i}}}"), false, Theme::Light, || {
                let seen = probes.replace(probes.get() + 1);
                seen == 1 // after parsing, before formula layout
            }),
            Err(RenderError::Cancelled)
        ));
    }

    for i in 0..128 {
        assert!(has_ink(
            &renderer
                .render_math(&format!("x_{{{i}}}"), true, Theme::Dark)
                .unwrap()
        ));
    }
    assert!(has_ink(
        &renderer
            .render_mermaid("flowchart LR\nA --> B", Theme::Light)
            .unwrap()
    ));
    assert!(!renderer.has_mermaid(Theme::Sepia));
}

#[test]
fn svg_preview_caps_pixel_dimensions_and_keeps_original_vector() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10000" height="20"><rect width="10000" height="20" fill="red"/></svg>"#;
    let preview = rasterize_svg(svg.to_owned()).unwrap();
    assert_eq!(preview.width, 4096);
    assert_eq!(preview.svg, svg);
    assert!(has_ink(&preview));
}

#[test]
fn mermaid_is_rounded_by_default_and_front_matter_chooses_another_look() {
    let renderer = Renderer::new();
    let graph = "flowchart LR\n  A[收集] --> B[整理]\n";
    let node = |svg: &str| {
        let at = svg.find(r#"class="basic label-container""#).expect("a node box");
        svg[at..at + svg[at..].find('>').unwrap()].to_owned()
    };
    let rounded = renderer.render_mermaid(graph, Theme::Light).unwrap().svg;
    assert!(node(&rounded).contains(" rx="), "{}", node(&rounded));
    assert!(rounded.contains("#eff6ff"), "NoteBoard's light node fill");
    let classic = format!("---\nconfig:\n  look: classic\n---\n{graph}");
    let classic = renderer.render_mermaid(&classic, Theme::Light).unwrap().svg;
    assert!(!node(&classic).contains(" rx="), "{}", node(&classic));
    let sketch = format!("---\nconfig:\n  look: handDrawn\n---\n{graph}");
    let sketch = renderer.render_mermaid(&sketch, Theme::Light).unwrap().svg;
    assert!(sketch.contains(r#"fill="none" stroke-dasharray="0 0""#), "{}", node(&sketch));
    assert_ne!(sketch, classic);
    for theme in [Theme::Sepia, Theme::Dark] {
        let svg = renderer.render_mermaid(graph, theme).unwrap().svg;
        assert!(node(&svg).contains(" rx="));
    }
}

#[test]
fn mermaid_labels_follow_the_document_font_and_sketches_use_their_own() {
    let renderer = Renderer::new();
    let graph = "flowchart LR\n  A[收集] --> B[整理]\n";
    let plain = renderer.render_mermaid(graph, Theme::Light).unwrap().svg;
    assert!(plain.contains("trebuchet"), "Mermaid's default font without a document font");
    let document = r#""LXGW WenKai", "Microsoft YaHei", sans-serif"#;
    let styled = renderer.render_mermaid_in_font(graph, Theme::Light, document, 1.0).unwrap();
    assert!(styled.svg.contains("LXGW WenKai") && !styled.svg.contains("trebuchet"));
    assert!(has_ink(&styled));

    let sketch = format!("---\nconfig:\n  look: handDrawn\n---\n{graph}");
    let first = renderer.render_mermaid_in_font(&sketch, Theme::Light, document, 1.0).unwrap().svg;
    let again = renderer.render_mermaid_in_font(&sketch, Theme::Light, document, 1.0).unwrap().svg;
    assert_eq!(first, again, "a fixed seed draws the same strokes every time");
    assert!(first.contains("Segoe Print") && !first.contains("LXGW WenKai"));
    assert!(first.contains("#bfdbfe"), "hatching in a fill strong enough to show on paper");
    let cylinder = renderer.render_mermaid(&format!("{sketch}  B --> C[(归档)]\n"), Theme::Light).unwrap().svg;
    assert!(cylinder.contains(".rough-node .outer-path {fill:#bfdbfe"), "unsketched shapes keep the fill");
    let init = format!("%%{{init: {{\"look\": \"handDrawn\"}}}}%%\n{graph}");
    assert!(crate::mermaid::hand_drawn(&init));
    assert!(!crate::mermaid::hand_drawn(&format!("---\nconfig:\n  look: classic\n---\n{graph}")));
}

#[test]
fn svg_combining_kana_survives_font_fallback() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="40"><text x="4" y="28" font-family="Arial, Microsoft YaHei">Aか&#x3099;</text></svg>"#;
    let fonts = crate::fonts::system();
    assert_eq!(crate::fonts::split_runs(svg, &fonts), svg);
    if fonts.faces().any(|face| face.families.iter().any(|(name, _)| name == "Microsoft YaHei")) {
        assert!(has_ink(&rasterize_svg(svg.to_owned()).unwrap()));
    }
}

#[test]
fn svg_text_takes_each_character_from_the_first_listed_font_that_has_it() {
    let fonts = crate::fonts::system();
    let installed =
        |name: &str| fonts.faces().any(|face| face.families.iter().any(|(family, _)| family == name));
    if !installed("Arial") || !installed("Microsoft YaHei") {
        return;
    }
    let label = |family: &str, text: &str| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="40"><text x="4" y="28" style="font-size:20px;font-family:{family}">{text}</text></svg>"#
        )
    };
    let listed = rasterize_svg(label("Arial, &quot;Microsoft YaHei&quot;", "整理笔记")).unwrap();
    let direct = rasterize_svg(label("&quot;Microsoft YaHei&quot;", "整理笔记")).unwrap();
    assert!(listed.rgba == direct.rgba, "CJK falls back to the listed font, not the first in the system");

    let mixed = label("Arial, &quot;Microsoft YaHei&quot;", "整理 Notes &amp; 收集");
    let split = crate::fonts::split_runs(&mixed, &fonts);
    let runs = concat!(
        r#"<tspan font-family="&quot;Microsoft YaHei&quot;, noteboard-resolved-run">整理 </tspan>"#,
        r#"<tspan font-family="&quot;Arial&quot;, noteboard-resolved-run">Notes &amp; </tspan>"#,
        r#"<tspan font-family="&quot;Microsoft YaHei&quot;, noteboard-resolved-run">收集</tspan>"#,
    );
    assert!(split.contains(runs), "{split}");
    assert!(has_ink(&rasterize_svg(mixed).unwrap()));
    let covered = label("&quot;Microsoft YaHei&quot;, Arial", "整理 Notes");
    assert!(matches!(crate::fonts::split_runs(&covered, &fonts), std::borrow::Cow::Borrowed(_)));
}
