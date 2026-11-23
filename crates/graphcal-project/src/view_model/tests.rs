use std::path::{Path, PathBuf};

use graphcal_io::RealFileSystem;

use super::*;
use crate::loader::load_project;
use crate::project_compiler::ProjectCompiler;

/// A sample multi-file project: a power budget that includes an EPS sheet and imports an index.
fn power_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/view_model/power_project")
        .canonicalize()
        .unwrap()
}

fn view_of(root: &Path, file: &str, evaluate: bool) -> ViewModel {
    let fs = RealFileSystem::rooted(root).unwrap();
    let entry = root.join(file);
    let project = load_project(&entry, Some(root), &fs).unwrap();
    let host_fns = graphcal_eval::host_fns::demo_registry();
    let checked = ProjectCompiler::new(&project)
        .host_fns(&host_fns)
        .check()
        .unwrap();
    let mut projection = project_view(&project, &checked).unwrap();
    if !evaluate {
        return projection.into_model();
    }
    let prepared = checked.prepare_with_host_fns(&host_fns).unwrap();
    let evaluated = prepared
        .evaluate(&prepared.binding_builder().finish().unwrap())
        .unwrap();
    projection.attach_evaluation(&evaluated);
    projection.into_model()
}

/// The node the module spells `label`.
fn node<'a>(view: &'a ViewModel, label: &str) -> &'a ViewNode {
    view.nodes
        .iter()
        .find(|node| node.label == label)
        .unwrap_or_else(|| panic!("no node `{label}`"))
}

fn id_of(view: &ViewModel, label: &str) -> ViewNodeId {
    node(view, label).id.clone()
}

fn labels(view: &ViewModel) -> Vec<&str> {
    view.nodes.iter().map(|node| node.label.as_str()).collect()
}

fn index<'a>(view: &'a ViewModel, id: &ViewIndexId) -> &'a ViewIndex {
    view.indexes
        .iter()
        .find(|index| index.id == *id)
        .unwrap_or_else(|| panic!("no index `{id}`"))
}

#[test]
fn power_max_structure_and_values() {
    let root = power_project_root();
    let view = view_of(&root, "src/power_project/power_max.gcl", true);

    assert_eq!(view.module.id, "power_project.power_max");
    assert_eq!(view.module.file, "src/power_project/power_max.gcl");
    assert_eq!(
        node(&view, "margin").doc.as_deref(),
        Some("Design margin on the required power.\nApplied on top of the summed bus power.")
    );
    assert_eq!(node(&view, "eta_dcdc").doc, None);
    assert_eq!(view.module.package, "power_project");
    // Source order: the include alias sits where the `include` is written.
    assert_eq!(
        &labels(&view)[..4],
        ["margin", "p_budget", "eta_dcdc", "p_unit"]
    );

    let indexes: Vec<(&str, Option<&str>, Vec<&str>)> = view
        .indexes
        .iter()
        .map(|index| {
            (
                index.name.as_str(),
                index.module.as_deref(),
                index
                    .entries
                    .iter()
                    .map(|entry| entry.display.as_str())
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        indexes,
        vec![
            (
                "Component",
                Some("power_project.components"),
                vec!["Obc", "Radio", "Heater", "Payload"]
            ),
            (
                "Mode",
                Some("power_project.components"),
                vec!["Safe", "Nominal", "Science"]
            ),
        ]
    );

    let duty = node(&view, "duty");
    assert_eq!(duty.kind, ViewNodeKind::Param);
    assert_eq!(duty.origin, ViewOrigin::Local);
    let axis_names: Vec<&str> = duty
        .axes
        .iter()
        .map(|axis| index(&view, axis).name.as_str())
        .collect();
    assert_eq!(axis_names, ["Component", "Mode"]);
    assert_eq!(duty.dimension.as_deref(), Some("Dimensionless"));
    assert_eq!(duty.unit, None);
    assert!(
        duty.expr
            .as_deref()
            .unwrap()
            .starts_with("table[Component, Mode] {")
    );
    let source = duty.source.as_ref().unwrap();
    assert_eq!(
        source.file.as_deref(),
        Some("src/power_project/power_max.gcl")
    );
    // The two `///` lines above `margin` push the table down by two.
    assert_eq!(source.line, 16);

    let p_required = node(&view, "p_required");
    assert_eq!(p_required.kind, ViewNodeKind::Node);
    assert_eq!(p_required.origin, ViewOrigin::Local);
    assert!(p_required.is_public);
    assert_eq!(
        p_required.deps,
        [id_of(&view, "margin"), id_of(&view, "p_total")]
    );
    assert_eq!(
        p_required.expr.as_deref(),
        Some("@p_total * (1.0 + @margin)")
    );
    // No display unit: shown in the SI label, as `graphcal eval` shows it.
    assert_eq!(p_required.unit.as_deref(), Some("m^2*kg/s^3"));
    let Some(ViewValue::Quantity { unit, .. }) = &p_required.value else {
        panic!("p_required has no quantity value");
    };
    assert_eq!(unit.as_deref(), Some("m^2*kg/s^3"));
}

#[test]
fn power_max_reads_other_modules() {
    let root = power_project_root();
    let view = view_of(&root, "src/power_project/power_max.gcl", true);
    let p_mean = node(&view, "p_mean");
    assert_eq!(p_mean.deps, [id_of(&view, "num"), id_of(&view, "p_total")]);
    let num = node(&view, "num");
    assert_eq!(num.kind, ViewNodeKind::Const);
    assert_eq!(num.origin, ViewOrigin::Imported);
    assert_eq!(num.module, "power_project.components");
    assert!(num.is_public);
    assert!(matches!(num.value, Some(ViewValue::Int { .. })));

    let budget = node(&view, "p_budget");
    assert_eq!(budget.kind, ViewNodeKind::Node);
    assert_eq!(budget.module, "power_project.eps");
    assert_eq!(budget.deps, Vec::<ViewNodeId>::new());
    // `include power_project.eps()` binds nothing.
    let ViewOrigin::Included { instance } = &budget.origin else {
        panic!("p_budget is no include member: {:?}", budget.origin);
    };
    assert_eq!(instance.name, "eps");
    assert!(!instance.bound);
    assert_eq!(budget.source.as_ref().unwrap().line, 23);
    assert!(
        budget
            .expr
            .as_deref()
            .unwrap()
            .starts_with("if @p_sun_avail")
    );
    assert_eq!(
        budget.source.as_ref().unwrap().file.as_deref(),
        Some("src/power_project/eps.gcl")
    );
    assert!(matches!(budget.value, Some(ViewValue::Quantity { .. })));

    let within_budget = node(&view, "within_budget");
    assert_eq!(within_budget.kind, ViewNodeKind::Assert);
    assert_eq!(within_budget.dimension.as_deref(), Some("Bool"));
    assert_eq!(
        within_budget.deps,
        [id_of(&view, "p_budget"), id_of(&view, "p_required")]
    );
    assert_eq!(
        within_budget.expr.as_deref(),
        Some("@p_required <= @p_budget")
    );
    assert!(matches!(
        within_budget.value,
        Some(ViewValue::Bool { value: true, .. })
    ));
}

#[test]
fn indexed_values_are_keyed_by_their_axis_entries() {
    let root = power_project_root();
    let view = view_of(&root, "src/power_project/power_max.gcl", true);
    let p_unit = node(&view, "p_unit");
    let axis = index(&view, &p_unit.axes[0]);
    let Some(ViewValue::Indexed { entries, .. }) = &p_unit.value else {
        panic!("p_unit is not indexed: {:?}", p_unit.value);
    };
    let keys: Vec<&str> = entries.iter().map(|entry| entry.key.as_str()).collect();
    let axis_keys: Vec<&str> = axis
        .entries
        .iter()
        .map(|entry| entry.key.as_str())
        .collect();
    assert_eq!(keys, axis_keys);
}

#[test]
fn structure_only_without_evaluation() {
    let root = power_project_root();
    let view = view_of(&root, "src/power_project/power_max.gcl", false);
    assert!(view.nodes.iter().all(|node| node.value.is_none()));
    assert!(!node(&view, "margin").is_public);
    // Units come from values: without an evaluation there is none.
    assert_eq!(node(&view, "p_total").unit, None);
    assert_eq!(node(&view, "p_total").dimension.as_deref(), Some("Power"));
}

#[test]
fn a_module_opened_alone_keeps_the_id_its_readers_use() {
    let root = power_project_root();
    let main = view_of(&root, "src/power_project/power_max.gcl", false);
    let eps = view_of(&root, "src/power_project/eps.gcl", false);
    assert_eq!(eps.module.id, node(&main, "p_budget").module);
    assert_eq!(eps.module.id, "power_project.eps");
}

fn single_file_project(source: &str) -> (crate::loader::LoadedProject, CheckedProjectFixture) {
    let mut fs = graphcal_io::InMemoryFileSystem::new();
    fs.add_file(
        graphcal_io::VirtualAbsolutePath::new("/proj/view.gcl").unwrap(),
        source.to_string(),
    )
    .unwrap();
    let project = load_project(Path::new("/proj/view.gcl"), Some(Path::new("/proj")), &fs).unwrap();
    let host_fns = graphcal_eval::host_fns::demo_registry();
    let checked = ProjectCompiler::new(&project)
        .host_fns(&host_fns)
        .check()
        .unwrap();
    (project, CheckedProjectFixture { checked, host_fns })
}

struct CheckedProjectFixture {
    checked: crate::project_compiler::CheckedProject,
    host_fns: graphcal_eval::host_fns::HostFunctionRegistry,
}

#[test]
fn single_file_project_projects() {
    let (project, fixture) = single_file_project(
        "node thrust: Dimensionless = 1.0;\nnode doubled: Dimensionless = @thrust * 2.0;\n",
    );
    let view = project_view(&project, &fixture.checked)
        .unwrap()
        .into_model();
    assert_eq!(view.module.id, "view");
    assert_eq!(view.module.file, "view.gcl");
    assert_eq!(view.nodes.len(), 2);
    assert_eq!(node(&view, "doubled").deps, [id_of(&view, "thrust")]);
}

/// The evaluated view of a one-file project.
fn evaluated_view_of_source(source: &str) -> ViewModel {
    let (project, fixture) = single_file_project(source);
    let mut projection = project_view(&project, &fixture.checked).unwrap();
    let prepared = fixture
        .checked
        .prepare_with_host_fns(&fixture.host_fns)
        .unwrap();
    let evaluated = prepared
        .evaluate(&prepared.binding_builder().finish().unwrap())
        .unwrap();
    projection.attach_evaluation(&evaluated);
    projection.into_model()
}

fn display_of(view: &ViewModel, label: &str) -> Option<String> {
    match &node(view, label).value {
        Some(ViewValue::Quantity { display, .. }) => Some(display.clone()),
        _ => None,
    }
}

#[test]
fn inline_dag_templates_stay_out_of_the_sheet() {
    // Both templates declare `x` and `out`; only their instances are read.
    let view = evaluated_view_of_source(
        "\
dag one {
    param x: Dimensionless = 1.0;
    pub node out: Dimensionless = @x;
}
dag two {
    param x: Dimensionless = 2.0;
    pub node out: Dimensionless = @x;
}
include one() as a;
include two() as b;
node y: Dimensionless = @a::out + @b::out;
",
    );
    let mut sorted = labels(&view);
    sorted.sort_unstable();
    assert_eq!(sorted, ["a::out", "b::out", "y"]);
    assert_eq!(
        node(&view, "y").deps,
        [id_of(&view, "a::out"), id_of(&view, "b::out")]
    );
    assert_eq!(node(&view, "a::out").kind, ViewNodeKind::Node);
    assert!(matches!(
        node(&view, "a::out").origin,
        ViewOrigin::Included { .. }
    ));
    assert_eq!(node(&view, "a::out").module, "view.one");
    assert_eq!(display_of(&view, "a::out").as_deref(), Some("1"));
    assert_eq!(display_of(&view, "b::out").as_deref(), Some("2"));
    assert_eq!(display_of(&view, "y").as_deref(), Some("3"));
}

#[test]
fn a_root_declaration_named_like_a_template_member_keeps_its_own_node() {
    let view = evaluated_view_of_source(
        "\
dag checked {
    param v: Dimensionless;
    pub node out: Dimensionless = @v * 2.0;
}
node out: Dimensionless = @checked(v: 3.0)::out;
include checked(v: 4.0) as also_fine;
node z: Dimensionless = @out + @also_fine::out;
",
    );
    assert_eq!(
        labels(&view),
        ["out", "z", "also_fine::out", "checked(…)::out"]
    );
    assert_eq!(
        node(&view, "z").deps,
        [id_of(&view, "out"), id_of(&view, "also_fine::out")]
    );
    assert_eq!(node(&view, "out").deps, [id_of(&view, "checked(…)::out")]);
    assert_ne!(id_of(&view, "out"), id_of(&view, "also_fine::out"));
    assert_eq!(display_of(&view, "out").as_deref(), Some("6"));
    assert_eq!(display_of(&view, "also_fine::out").as_deref(), Some("8"));
}

#[test]
fn the_outputs_inline_calls_read_are_nodes_of_their_own() {
    let view = evaluated_view_of_source(
        "\
dag lib {
    param gain: Dimensionless = 1.0;
    pub node out: Dimensionless = @gain;
}
param k: Dimensionless = 2.0;
node y: Dimensionless = @lib(gain: @k)::out + @lib(gain: 3.0)::out + @lib()::gain;
assert positive = @lib()::out > 0.0;
",
    );
    let by_id = |id: &ViewNodeId| {
        view.nodes
            .iter()
            .find(|node| &node.id == id)
            .unwrap_or_else(|| panic!("no node `{id}`"))
    };
    let y = node(&view, "y");
    let reads: Vec<&ViewNode> = y.deps.iter().map(by_id).collect();
    let read_labels: Vec<&str> = reads.iter().map(|node| node.label.as_str()).collect();
    assert_eq!(
        read_labels,
        ["k", "lib(…)::out", "lib(…)::out", "lib(…)::gain"]
    );
    // Each call has a node of its own.
    assert_ne!(reads[1].id, reads[2].id);
    let [assert_read] = node(&view, "positive").deps.as_slice() else {
        panic!("the assertion reads one call");
    };
    assert!(!y.deps.contains(assert_read));

    let instance = |node: &ViewNode| match &node.origin {
        ViewOrigin::Called { instance } => instance.clone(),
        other => panic!("`{}` is no call output: {other:?}", node.label),
    };
    assert_eq!(
        instance(reads[1]),
        ViewCall {
            name: "lib(…)".to_string(),
            bound: true,
        }
    );
    assert!(!instance(by_id(assert_read)).bound);
    assert_eq!(reads[1].name, "out");
    assert_eq!(reads[1].kind, ViewNodeKind::Node);
    assert_eq!(reads[3].kind, ViewNodeKind::Param);
    // A call is evaluated in place: its output has no value of its own.
    assert!(reads[1].value.is_none());
    assert_eq!(display_of(&view, "y").as_deref(), Some("6"));
}

#[test]
fn a_coordinate_axis_lists_its_entries_under_the_keys_of_its_values() {
    // The reproduction of #2060: every cell over a coordinate index showed
    // `—` because the axis and the values named their entries differently.
    let view = evaluated_view_of_source(
        "\
index TimeStep = range(0.0 s, 1.0 s, step: 0.5 s);
param x0: Dimensionless = 1.0;
node x: Dimensionless[TimeStep] = for t: TimeStep { @x0 * 2.0 };
",
    );
    let x = node(&view, "x");
    let axis = index(&view, &x.axes[0]);
    assert_eq!(axis.name, "TimeStep");
    let displays: Vec<&str> = axis.entries.iter().map(|e| e.display.as_str()).collect();
    assert_eq!(displays, ["0 s", "0.5 s", "1 s"]);
    let Some(ViewValue::Indexed { entries, .. }) = &x.value else {
        panic!("x is not indexed: {:?}", x.value);
    };
    let keys: Vec<&str> = entries.iter().map(|entry| entry.key.as_str()).collect();
    let axis_keys: Vec<&str> = axis
        .entries
        .iter()
        .map(|entry| entry.key.as_str())
        .collect();
    assert_eq!(keys, axis_keys);
}

#[test]
fn a_fin_axis_is_listed_with_its_positions() {
    let view = evaluated_view_of_source("node v: Dimensionless[Fin(3)] = for i: Fin(3) { 1.0 };\n");
    let v = node(&view, "v");
    let axis = index(&view, &v.axes[0]);
    assert_eq!(axis.name, "Fin(3)");
    assert_eq!(axis.module, None);
    assert_eq!(axis.entries.len(), 3);
    let Some(ViewValue::Indexed { entries, .. }) = &v.value else {
        panic!("v is not indexed: {:?}", v.value);
    };
    let keys: Vec<&str> = entries.iter().map(|entry| entry.key.as_str()).collect();
    let axis_keys: Vec<&str> = axis
        .entries
        .iter()
        .map(|entry| entry.key.as_str())
        .collect();
    assert_eq!(keys, axis_keys);
}

fn bare_node(id: &ViewNodeId, deps: &[&ViewNodeId]) -> ViewNode {
    ViewNode {
        id: id.clone(),
        label: id.to_string(),
        name: id.to_string(),
        module: "m".to_string(),
        kind: ViewNodeKind::Node,
        origin: ViewOrigin::Local,
        element: ViewElement::Quantity,
        axes: Vec::new(),
        dimension: None,
        unit: None,
        is_public: false,
        deps: deps.iter().map(|dep| (*dep).clone()).collect(),
        expr: None,
        doc: None,
        source: None,
        receives: None,
        value: None,
        unavailable: None,
        presentation: Vec::new(),
    }
}

#[test]
fn node_references_reject_a_shared_id_and_a_dangling_dependency() {
    use super::project::check_node_references;

    let view =
        evaluated_view_of_source("node a: Dimensionless = 1.0;\nnode b: Dimensionless = @a;\n");
    let (a, b) = (id_of(&view, "a"), id_of(&view, "b"));
    assert!(check_node_references(&[bare_node(&a, &[]), bare_node(&b, &[&a])]).is_ok());
    assert!(matches!(
        check_node_references(&[bare_node(&a, &[]), bare_node(&a, &[])]),
        Err(ViewProjectionError::DuplicateNodeId { id }) if id == a
    ));
    assert!(matches!(
        check_node_references(&[bare_node(&b, &[&a])]),
        Err(ViewProjectionError::UnknownDependency { node, dependency })
            if node == b && dependency == a
    ));
}

#[test]
fn an_include_with_arguments_is_marked_bound() {
    let view = evaluated_view_of_source(
        "\
dag lib {
    param gain: Dimensionless = 1.0;
    pub node out: Dimensionless = @gain;
}
include lib(gain: 2.0) as p;
include lib() as q;
node y: Dimensionless = @p::out + @q::out;
",
    );
    let instance = |label: &str| match &node(&view, label).origin {
        ViewOrigin::Included { instance } => instance.clone(),
        other => panic!("`{label}` is no include member: {other:?}"),
    };
    assert_eq!(instance("p::out").name, "p");
    assert!(instance("p::out").bound);
    assert_eq!(instance("q::out").name, "q");
    assert!(!instance("q::out").bound);
    assert_eq!(node(&view, "y").origin, ViewOrigin::Local);
    assert_eq!(display_of(&view, "p::out").as_deref(), Some("2"));
}

/// The text the view would replace for `label`: its `expr`, and the source
/// sliced by its `expr_range` (lines and UTF-16 columns).
fn expr_and_range_text(view: &ViewModel, source: &str, label: &str) -> (String, String) {
    let node = node(view, label);
    let range = node
        .source
        .as_ref()
        .and_then(|source| source.expr_range)
        .unwrap_or_else(|| panic!("`{label}` has no expression range"));
    let offset = |position: ViewPosition| -> usize {
        let line_start: usize = source
            .split_inclusive('\n')
            .take(position.line as usize)
            .map(str::len)
            .sum();
        let line = &source[line_start..];
        let mut units: usize = 0;
        let mut bytes: usize = 0;
        for ch in line.chars() {
            if units >= position.character as usize {
                break;
            }
            units = units.saturating_add(ch.len_utf16());
            bytes = bytes.saturating_add(ch.len_utf8());
        }
        line_start.saturating_add(bytes)
    };
    let text = source[offset(range.start)..offset(range.end)].to_string();
    (node.expr.clone().unwrap(), text)
}

#[test]
fn the_expression_range_covers_the_whole_text_after_the_equals_sign() {
    // The reproduction of #2062: a range that starts after an opening `(`
    // turned an edit of `z` into `(5.0;`.
    let source = "\
node a: Dimensionless = 1.0;
node y: Dimensionless = (@a + 2.0) * 3.0;
node z: Dimensionless = (@a);
node nested: Dimensionless = ((@a) + (2.0));
param p: Dimensionless = (1.5);
const node c: Dimensionless = (2.5);
node multi: Dimensionless = (@a
    // a comment inside
    + 1.0) // a comment after
    ;
assert ok = (@y) > 0.0;
";
    let view = evaluated_view_of_source(source);
    for (label, expected) in [
        ("y", "(@a + 2.0) * 3.0"),
        ("z", "(@a)"),
        ("nested", "((@a) + (2.0))"),
        ("p", "(1.5)"),
        ("c", "(2.5)"),
        ("multi", "(@a\n    // a comment inside\n    + 1.0)"),
        ("ok", "(@y) > 0.0"),
    ] {
        let (expr, text) = expr_and_range_text(&view, source, label);
        assert_eq!(expr, expected, "expr of `{label}`");
        assert_eq!(text, expected, "range of `{label}`");
    }
}

#[test]
fn the_expression_range_counts_utf16_columns() {
    // `π` is one UTF-16 unit and two bytes; `𝑥` is two units and four bytes.
    let source = "\
/// π and 𝑥 before the declaration do not shift it.
node a: Dimensionless = 1.0;
node b: Dimensionless = (@a) * 2.0; // π𝑥
";
    let view = evaluated_view_of_source(source);
    let (expr, text) = expr_and_range_text(&view, source, "b");
    assert_eq!(expr, "(@a) * 2.0");
    assert_eq!(text, expr);
}

#[test]
fn every_written_cell_has_a_range_and_the_keys_of_its_value() {
    // The reproduction of #2063: the columns of a multi-declaration table
    // shared one range, so no cell could be edited.
    let source = "\
pub index I = { A, B };
param n: Int = 2;
param x: Power[I],
param y: Dimensionless[I]
  = table[I, (_, _)] {
      : _, _;
      A: 1.0 W, sqrt(2.0);
      B: 4.0 W, 5.0;
  };
param t: Dimensionless[I] = table[I] {
    A: 6.0;
    B: 7.0;
};
";
    let view = evaluated_view_of_source(source);
    assert_eq!(node(&view, "n").element, ViewElement::Int);
    assert_eq!(node(&view, "x").element, ViewElement::Quantity);
    let cells = |label: &str| -> Vec<(Vec<String>, String)> {
        let node = node(&view, label);
        let Some(ViewValue::Indexed { entries, .. }) = &node.value else {
            panic!("`{label}` is not indexed");
        };
        let source_of = node.source.as_ref().unwrap();
        source_of
            .cells
            .iter()
            .map(|cell| {
                // Each cell keys an entry of the value.
                assert!(
                    entries
                        .iter()
                        .any(|entry| [entry.key.clone()] == cell.keys.as_slice())
                );
                let line = source.lines().nth(cell.range.start.line as usize).unwrap();
                let text =
                    &line[cell.range.start.character as usize..cell.range.end.character as usize];
                (cell.keys.clone(), text.to_string())
            })
            .collect()
    };
    let keyed = |keys: &[(&str, &str)]| -> Vec<(Vec<String>, String)> {
        keys.iter()
            .map(|(key, text)| (vec![(*key).to_string()], (*text).to_string()))
            .collect()
    };
    assert_eq!(cells("x"), keyed(&[("A", "1.0 W"), ("B", "4.0 W")]));
    assert_eq!(cells("y"), keyed(&[("A", "sqrt(2.0)"), ("B", "5.0")]));
    assert_eq!(cells("t"), keyed(&[("A", "6.0"), ("B", "7.0")]));
    // No column owns the shared table text; a table of its own does.
    let range = |label: &str| node(&view, label).source.as_ref().unwrap().expr_range;
    assert!(range("x").is_none());
    assert!(range("y").is_none());
    assert!(range("t").is_some());
    assert!(node(&view, "n").source.as_ref().unwrap().cells.is_empty());
}

#[test]
fn dimensions_and_units_follow_the_declaration_and_graphcal_eval() {
    // The reproduction of #2070: a torque was shown in joules.
    let view = evaluated_view_of_source(
        "\
dim Torque = Force * Length;
node t: Torque = 2.0 N * 1.5 m;
node r: Dimensionless / Time = 2.0 / 1.0 s;
node d: Length = 2.0 km -> km;
",
    );
    let shown = |label: &str| {
        let node = node(&view, label);
        (
            node.dimension.clone().unwrap(),
            display_of(&view, label).unwrap(),
        )
    };
    assert_eq!(
        shown("t"),
        ("Torque".to_string(), "3 m^2*kg/s^2".to_string())
    );
    assert_eq!(
        shown("r"),
        ("Dimensionless / Time".to_string(), "2 s^-1".to_string())
    );
    assert_eq!(shown("d"), ("Length".to_string(), "2 km".to_string()));
}

#[test]
fn a_value_its_display_unit_cannot_show_is_reported_on_its_own_node() {
    // The reproduction of #2077: one failed display unit emptied every later
    // node in the language server and failed `graphcal view` as a whole.
    let view = evaluated_view_of_source(
        "\
node first: Dimensionless = 1.0;
node huge: Length = 1.0e305 km -> mm;
node last: Dimensionless = 2.0;
",
    );
    assert_eq!(display_of(&view, "first").as_deref(), Some("1"));
    assert_eq!(display_of(&view, "last").as_deref(), Some("2"));
    assert_eq!(display_of(&view, "huge").as_deref(), Some("1e308 m"));
    let problems = &node(&view, "huge").presentation;
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("SI value retained"), "{problems:?}");
    assert_eq!(node(&view, "first").presentation, Vec::<String>::new());
}

#[test]
fn a_table_with_an_unfinished_cell_shows_its_other_cells() {
    let view = evaluated_view_of_source(
        "\
index Part = { Wheel, Bracket, Panel };
node qty: Int[Part] = table[Part] { Wheel: 4; Bracket: todo<Int> {}; Panel: 2; };
",
    );
    let qty = node(&view, "qty");
    assert_eq!(qty.unavailable, Some(ViewUnavailable::Todo));
    let Some(ViewValue::Indexed { entries, .. }) = &qty.value else {
        panic!("expected the cells of `qty`, got {:?}", qty.value);
    };
    let shown = entries
        .iter()
        .map(|entry| match &entry.value {
            ViewValue::Int { display } | ViewValue::Unavailable { display } => display.as_str(),
            other => panic!("unexpected cell {other:?}"),
        })
        .collect::<Vec<_>>();
    assert_eq!(shown, ["4", "TODO", "2"]);
    assert!(matches!(entries[1].value, ViewValue::Unavailable { .. }));
}

#[test]
fn a_param_that_only_names_another_value_says_which() {
    let views = evaluated_views_of_package(
        &[
            (
                "nominal.gcl",
                "pub const node margin: Dimensionless = 0.2;\npub const node limit: Power = 150.0 W;\n",
            ),
            (
                "sheet.gcl",
                "\
import review.nominal as n;
param margin: Dimensionless = @n::margin;
param wrapped: Dimensionless = (@n::margin);
param scaled: Dimensionless = @n::margin * 2.0;
param shown: Power = @n::limit -> W;
param own: Dimensionless = 0.5;
param local_copy: Dimensionless = @own;
node total: Dimensionless = @margin + @own;
",
            ),
        ],
        "sheet.gcl",
    );
    let view = views.get(&ViewTarget::Module).unwrap();
    let receives = |label| node(view, label).receives.clone();
    assert_eq!(receives("margin"), Some(id_of(view, "n::margin")));
    assert_eq!(receives("local_copy"), Some(id_of(view, "own")));
    // A default that computes or converts is a value of its own.
    assert_eq!(receives("scaled"), None);
    assert_eq!(receives("shown"), None);
    assert_eq!(receives("own"), None);
    assert_eq!(receives("total"), None);
    assert_eq!(receives("n::margin"), None);
    // Parentheses add nothing to the reference.
    assert_eq!(receives("wrapped"), Some(id_of(view, "n::margin")));
}

#[test]
fn a_missing_value_names_the_unfinished_formula_behind_it() {
    let view = evaluated_view_of_source(
        "\
const node k: Mass = todo<Mass> {};
param p: Mass = @k;
node missing: Length = todo<Length> {};
node waiting: Length = 2.0 * @missing;
node both: Dimensionless = @p / 1.0 kg + @waiting / 1.0 m;
node known: Mass = 1.0 kg;
node failed: Dimensionless = 1.0 / (@known / 1.0 kg - 1.0);
assert pending = @missing > 0.0 m;
",
    );
    let unavailable = |label| node(&view, label).unavailable.clone();
    let blocked = |names: &[&str]| {
        Some(ViewUnavailable::Blocked {
            unfinished: names.iter().map(ToString::to_string).collect(),
        })
    };
    assert_eq!(unavailable("k"), Some(ViewUnavailable::Todo));
    assert_eq!(unavailable("missing"), Some(ViewUnavailable::Todo));
    assert_eq!(unavailable("p"), blocked(&["k"]));
    assert_eq!(unavailable("waiting"), blocked(&["missing"]));
    // The holes themselves, not the blocked nodes in between.
    assert_eq!(unavailable("both"), blocked(&["k", "missing"]));
    assert_eq!(unavailable("pending"), blocked(&["missing"]));
    // A value, and a value that failed to evaluate, carry no such reason.
    assert_eq!(unavailable("known"), None);
    assert_eq!(unavailable("failed"), None);
    assert!(node(&view, "known").value.is_some());
    for label in ["k", "p", "missing", "waiting", "both", "failed", "pending"] {
        assert!(node(&view, label).value.is_none(), "{label}");
    }
}

/// Every target of `entry` in a package `review` of `files` (under
/// `src/review/`), with the root's evaluation attached.
fn evaluated_views_of_package(files: &[(&str, &str)], entry: &str) -> ViewModels {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let sources = root.join("src/review");
    std::fs::create_dir_all(&sources).unwrap();
    std::fs::write(root.join("graphcal.toml"), "[package]\nname = \"review\"\n").unwrap();
    for (name, source) in files {
        std::fs::write(sources.join(name), source).unwrap();
    }
    let fs = RealFileSystem::rooted(&root).unwrap();
    let project = load_project(&sources.join(entry), Some(&root), &fs).unwrap();
    let host_fns = graphcal_eval::host_fns::demo_registry();
    let checked = ProjectCompiler::new(&project)
        .host_fns(&host_fns)
        .check()
        .unwrap();
    let mut projections = project_views(&project, &checked).unwrap();
    let prepared = checked.prepare_with_host_fns(&host_fns).unwrap();
    let evaluated = prepared
        .evaluate(&prepared.binding_builder().finish().unwrap())
        .unwrap();
    projections.attach_evaluation(&evaluated);
    projections.into_models()
}

/// The include instance `label` is read through.
fn instance_of(view: &ViewModel, label: &str) -> ViewInstance {
    match &node(view, label).origin {
        ViewOrigin::Included { instance } => instance.clone(),
        other => panic!("`{label}` is no include member: {other:?}"),
    }
}

/// The view of the instance `label` of `view` is read through.
fn instance_view<'a>(views: &'a ViewModels, view: &ViewModel, label: &str) -> &'a ViewModel {
    views
        .get(&ViewTarget::Instance {
            instance: instance_of(view, label).id,
        })
        .unwrap_or_else(|| panic!("no view of the instance `{label}` is read through"))
}

fn quantity_display(view: &ViewModel, label: &str) -> String {
    display_of(view, label).unwrap_or_else(|| panic!("`{label}` has no quantity value"))
}

const LIB: &str = "\
param gain: Dimensionless = 1.0;
pub node out: Dimensionless = @gain;
node twice: Dimensionless = @out * 2.0;
assert positive = @out > 0.0;
";

const MAIN: &str = "include review.lib(gain: 2.0) as p;\nnode y: Dimensionless = @p::out;\n";

#[test]
fn an_instance_shows_the_values_its_include_gives() {
    // The example of #2079: a pane for `p` showed `lib` evaluated alone
    // (`out = 1`) and wired it to `y` as the producer of 2.
    let views = evaluated_views_of_package(&[("lib.gcl", LIB), ("main.gcl", MAIN)], "main.gcl");
    let root = views.module();
    assert_eq!(root.target, ViewSubject::Module);
    assert_eq!(quantity_display(root, "y"), "2");

    let p = instance_view(&views, root, "p::out");
    assert_eq!(p.module.id, "review.lib");
    assert_eq!(p.module.file, "src/review/lib.gcl");
    let ViewSubject::Instance { root: of, instance } = &p.target else {
        panic!("not an instance view: {:?}", p.target);
    };
    assert_eq!(of, &root.module);
    assert_eq!(instance, &instance_of(root, "p::out"));
    assert!(instance.bound);
    assert_eq!(labels(p), ["gain", "out", "twice", "positive"]);
    assert!(p.nodes.iter().all(|node| node.origin == ViewOrigin::Local));
    assert_eq!(quantity_display(p, "gain"), "2");
    assert_eq!(quantity_display(p, "out"), "2");
    assert_eq!(quantity_display(p, "twice"), "4");
    assert!(matches!(
        node(p, "positive").value,
        Some(ViewValue::Bool { value: true, .. })
    ));
    // The instance's `out` is the node `y` reads: one id joins the two views.
    assert_eq!(id_of(p, "out"), id_of(root, "p::out"));
    assert_eq!(node(root, "y").deps, [id_of(p, "out")]);
    assert_eq!(node(p, "twice").deps, [id_of(p, "out")]);
}

#[test]
fn an_instance_is_a_target_apart_from_its_module_alone() {
    let views = evaluated_views_of_package(&[("lib.gcl", LIB), ("main.gcl", MAIN)], "main.gcl");
    let lib = evaluated_views_of_package(&[("lib.gcl", LIB), ("main.gcl", MAIN)], "lib.gcl");
    let alone = lib.module();
    let p = instance_view(&views, views.module(), "p::out");
    assert_eq!(alone.module, p.module);
    assert_eq!(quantity_display(alone, "out"), "1");
    for label in ["gain", "out", "twice", "positive"] {
        assert_ne!(id_of(alone, label), id_of(p, label), "{label}");
    }
    let unknown = ViewTarget::Instance {
        instance: ViewInstanceId::from_wire("no such instance".to_string()),
    };
    assert!(views.get(&unknown).is_none());
}

#[test]
fn a_bound_param_is_defined_by_the_include_argument() {
    let main = "include review.lib(gain: 2.5 * 2.0) as p;\nnode y: Dimensionless = @p::out;\n";
    let views = evaluated_views_of_package(&[("lib.gcl", LIB), ("main.gcl", main)], "main.gcl");
    let p = instance_view(&views, views.module(), "p::out");
    let gain = node(p, "gain");
    assert_eq!(quantity_display(p, "gain"), "5");
    // Editing it edits the argument in main.gcl, not the template's default.
    let source = gain.source.as_ref().unwrap();
    assert_eq!(source.file.as_deref(), Some("src/review/main.gcl"));
    assert_eq!(source.line, 1);
    assert_eq!(gain.expr.as_deref(), Some("2.5 * 2.0"));
    let range = source.expr_range.unwrap();
    assert_eq!(range.start.line, 0);
    assert_eq!(
        &main[range.start.character as usize..range.end.character as usize],
        "2.5 * 2.0"
    );
    // A declaration the include leaves alone stays in the template.
    let out = node(p, "out");
    assert_eq!(
        out.source.as_ref().unwrap().file.as_deref(),
        Some("src/review/lib.gcl")
    );
    assert_eq!(out.expr.as_deref(), Some("@gain"));
}

#[test]
fn a_nested_instance_reads_its_includer_through_the_arguments() {
    let inner = "param k: Dimensionless = 1.0;\npub node x: Dimensionless = @k * 10.0;\n";
    let outer = "\
param gain: Dimensionless = 1.0;
include review.inner(k: @gain) as q;
pub node out: Dimensionless = @q::x;
";
    let main = "include review.outer(gain: 3.0) as p;\nnode y: Dimensionless = @p::out;\n";
    let views = evaluated_views_of_package(
        &[
            ("inner.gcl", inner),
            ("outer.gcl", outer),
            ("main.gcl", main),
        ],
        "main.gcl",
    );
    let p = instance_view(&views, views.module(), "p::out");
    assert_eq!(quantity_display(p, "out"), "30");
    let q = instance_view(&views, p, "q::x");
    assert_eq!(q.module.id, "review.inner");
    assert_eq!(quantity_display(q, "k"), "3");
    assert_eq!(quantity_display(q, "x"), "30");
    // `k` is bound to the includer's `gain`: the same node as in `p`'s view.
    let gain = node(q, "gain");
    assert_eq!(gain.origin, ViewOrigin::Includer);
    assert_eq!(gain.id, id_of(p, "gain"));
    assert_eq!(node(q, "k").deps, std::slice::from_ref(&gain.id));
    assert_eq!(node(q, "k").expr.as_deref(), Some("@gain"));
    assert_eq!(
        node(q, "k").source.as_ref().unwrap().file.as_deref(),
        Some("src/review/outer.gcl")
    );
}

#[test]
fn an_inline_dag_instance_edits_the_cells_of_its_own_body() {
    // PRJ-5: the cells of an instance of an inline DAG were taken from a
    // same-named declaration of the file root, so editing one rewrote it.
    let lib = "\
pub index I = { A, B };
param p: Dimensionless[I] = table[I] { A: 1.0; B: 2.0; };
pub node s: Dimensionless = sum(@p);
pub dag inner {
    import review.lib::{index I};
    param p: Dimensionless[I] = table[I] { A: 10.0; B: 20.0; };
    pub node q: Dimensionless = sum(@p);
}
";
    let main = "include review.lib.inner()::{ q };\n";
    let views = evaluated_views_of_package(&[("lib.gcl", lib), ("main.gcl", main)], "main.gcl");
    let inner = instance_view(&views, views.module(), "q");
    let source = node(inner, "p").source.as_ref().unwrap();
    assert_eq!(source.file.as_deref(), Some("src/review/lib.gcl"));
    let cells: Vec<_> = source
        .cells
        .iter()
        .map(|cell| {
            let line = lib.lines().nth(cell.range.start.line as usize).unwrap();
            let text =
                &line[cell.range.start.character as usize..cell.range.end.character as usize];
            (cell.keys.clone(), cell.range.start.line, text.to_string())
        })
        .collect();
    assert_eq!(
        cells,
        [
            (vec!["A".to_string()], 5, "10.0".to_string()),
            (vec!["B".to_string()], 5, "20.0".to_string()),
        ]
    );
}

#[test]
fn an_inline_dag_instance_without_a_same_named_root_declaration_has_cells() {
    // PRJ-5: without a file-root `p`, the instance's table had no cells.
    let lib = "\
pub index I = { A, B };
pub dag inner {
    import review.lib::{index I};
    param p: Dimensionless[I] = table[I] { A: 10.0; B: 20.0; };
    pub node q: Dimensionless = sum(@p);
}
";
    let main = "include review.lib.inner()::{ q };\n";
    let views = evaluated_views_of_package(&[("lib.gcl", lib), ("main.gcl", main)], "main.gcl");
    let inner = instance_view(&views, views.module(), "q");
    let source = node(inner, "p").source.as_ref().unwrap();
    assert_eq!(source.cells.len(), 2, "{:?}", source.cells);
}

#[test]
fn a_value_a_facade_reexports_is_presented_as_its_public_output() {
    // `facade` re-exports `out` from its own include of `lib` (#2259).
    let views = evaluated_views_of_package(
        &[
            ("lib.gcl", LIB),
            (
                "facade.gcl",
                "include review.lib(gain: 2.0)::{ pub out };\n",
            ),
            ("main.gcl", "include review.facade()::{ out };\n"),
        ],
        "main.gcl",
    );
    let root = views.module();
    assert_eq!(labels(root), ["out"]);
    assert!(node(root, "out").is_public);
    assert_eq!(quantity_display(root, "out"), "2");
}
