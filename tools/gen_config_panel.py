#!/usr/bin/env python
"""Generate the editor's config panel from `src/app/config.rs`.

Generated, not hand-written, for the reason the `.pyi` stubs are: a second
mirror of the config written by hand goes stale silently. A field added to the
Rust struct gets a widget here without anyone remembering to add one, and
`tests/test_config_panel.py` fails if the checked-in file drifts.

**The struct's nesting is the grouping.** `Config` is a struct of sub-structs
-- `shading`, `light`, `shadows`, ... -- and each becomes one collapsing
header holding its own fields, in declaration order. There is no prefix table
and no `:group:` marker any more; to move a field, move it in the struct, and
the panel, the Python surface and the docs all follow.

One `pub fn` per group and nothing else: the right-hand panel in
`simulation_panel.rs` composes them under topic headers shared with the entity
they describe -- the Sun's position beside the Sun's colour -- so which groups
go together is a decision made there, in one place, by hand.

Every field is one row, `widgets::setting`: its name in a column on the
left, its control filling the right, as VS Code lays out its settings. The
widgets used to each lay themselves out -- a checkbox's name after the box, a
slider's to its right, a drag field's as a prefix -- so no two lined up.

What the Rust source cannot say, the doc comments can:

    /// :label: window width    what the widget is called, when the field
                               name alone is ambiguous
    /// :range: 0..=16          slider bounds instead of a drag field
    /// :log:                   that slider logarithmic, for a range of
                               decades (an exposure: 0.1..=1000.0)
    /// :step: 0.01             drag speed
    /// :choices: 1 = off, 2, 4
                               a list of those values instead of a slider
                               (integers only), what follows `=` the
                               value's hover text
    /// :when: msaa == 1        the row only while that holds, the field
                               named in its own group, or with its group
                               (`light.sun_as_point == false`) in another;
                               clauses joined by `&&` each so, a method of
                               the field's (`gamma.is_some()`) as well, and
                               an enum's variant by its own name
                               (`method == ShadowMethod::Rays`)
    /// :some: 2.2              an optional number: the value it takes when
                               ticked (else 0)
    /// :skip:                  no widget (edited from a script, not by hand)
    /// :section: Editor        AppConfig only: this field and the ones after
                               it, up to the next marker, are the app tab's
                               section of that name

Everything else is inferred from the type. An enum's field is a list of its
variants, each variant's doc its hover.

`AppConfig` is flat -- `app.config.theme`, not `app.config.window.theme` --
so it cannot group by nesting the way `Config` does, and `:section:` is how
its fields are gathered under the app tab's headers instead. One function per
section, `app_<name>`, composed with icons in `gui/mod.rs`.
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

ENUMS = {
    "crate::app::axes::AxesStyle": ("src/app/axes.rs", "AxesStyle"),
    "AxesStyle": ("src/app/axes.rs", "AxesStyle"),
    "HudAnchor": ("src/app/config.rs", "HudAnchor"),
    "UiTheme": ("src/app/config.rs", "UiTheme"),
    "ShadowMethod": ("src/app/config.rs", "ShadowMethod"),
    "ColorMode": ("src/app/config.rs", "ColorMode"),
    "SrgbMode": ("src/app/config.rs", "SrgbMode"),
    "StretchScale": ("src/app/config.rs", "StretchScale"),
    "StretchLimits": ("src/app/config.rs", "StretchLimits"),
}
# Config's groups, `shading`, `light`, ...: a `:when:` clause naming one
# first is about a field of that group. Filled in by `main`.
GROUPS: set[str] = set()
SOURCE = ROOT / "src/app/config.rs"
TARGET = ROOT / "src/app/gui/config_panel.rs"

# Header text per group field. Anything not listed is the field name,
# capitalised.
TITLES = {
    "data": "Data colouring",
    "colorbar": "Colour bar",
    "hud": "HUD",
    "axes": "Axes & gizmo",
    "controls": "Controls",
    "debug": "Debug",
}


def variants(rust: str) -> list[tuple[str, str]] | None:
    """-> [(variant, hover)] for an enum the panel knows, the hover its doc's
    first paragraph; None for any other type."""
    if rust not in ENUMS:
        return None
    path, name = ENUMS[rust]
    text = (ROOT / path).read_text(encoding="utf-8")
    m = re.search(r"pub enum %s \{(.*?)\n\}" % name, text, re.S)
    if not m:
        return None
    out = []
    for vm in re.finditer(r"((?:^[ \t]*///[^\n]*\n)*)[ \t]*(\w+)\s*,", m.group(1), re.M):
        doc = "\n".join(line.strip().removeprefix("///").strip() for line in vm.group(1).splitlines())
        out.append((vm.group(2), summary(doc)))
    return out


def condition(path: str, when: str) -> str:
    """A `:when:` marker as the Rust it tests: each clause about a field of
    the row's own group, or of the group it names first, and an enum's
    variants by their full path."""
    own = path.rsplit(".", 1)[0]
    root = path.split(".", 1)[0]
    clauses = []
    for clause in when.split("&&"):
        clause = clause.strip()
        head = re.match(r"\w+", clause).group(0)
        # `light.sun_as_point == false`: another group's field; a method of
        # the row's own, `gamma.is_some()`, is not.
        group = root if head in GROUPS and clause[len(head):].startswith(".") else own
        clauses.append(f"{group}.{clause}")
    text = " && ".join(clauses)
    for rust, (file, name) in ENUMS.items():
        if file == "src/app/config.rs":
            text = re.sub(rf"(?<![\w:]){name}::", f"crate::app::config::{name}::", text)
    return text


def fields(struct: str, src: str):
    """-> [(name, rust_type, doc)] for one struct, in declaration order."""
    m = re.search(r"pub struct %s \{(.*?)\n\}" % struct, src, re.S)
    if not m:
        return []
    out = []
    for fm in re.finditer(
        r"((?:^[ \t]*///[^\n]*\n)*)[ \t]*pub (\w+): ([^,\n]+),", m.group(1), re.M
    ):
        doc = "\n".join(
            line.strip().removeprefix("///").strip()
            for line in (fm.group(1) or "").splitlines()
        ).strip()
        out.append((fm.group(2), fm.group(3).strip(), doc))
    return out


def marker(doc: str, name: str):
    m = re.search(rf"^:{name}:\s*(.*)$", doc, re.M)
    return m.group(1).strip() if m else None


def summary(doc: str) -> str:
    body = "\n".join(l for l in doc.splitlines() if not l.startswith(":"))
    body = body.strip().split("\n\n")[0].replace("\n", " ").strip()
    return body.replace("\\", "\\\\").replace('"', '\\"')


def widget(path: str, name: str, rust: str, doc: str) -> list[str]:
    """Rust lines drawing one field as a `setting` row, or [] to skip it."""
    if marker(doc, "skip") is not None:
        return []
    hover = summary(doc)
    rng = marker(doc, "range")
    step = marker(doc, "step")
    choices = marker(doc, "choices")
    when = marker(doc, "when")
    label = marker(doc, "label") or name

    def row(body: list[str], toggle: bool = False) -> list[str]:
        """`body` is the closure's lines, drawing the control -- or, a
        `toggle`, the bool itself: Blender's row of one, the name after the box
        in the field column."""
        if toggle:
            lines = [f'    widgets::toggle(ui, "{label}", "{hover}", &mut {body[0]});']
        elif len(body) == 1:
            lines = [f'    setting(ui, "{label}", "{hover}", |ui| {body[0]});']
        else:
            lines = (
                [f'    setting(ui, "{label}", "{hover}", |ui| {{']
                + [f"        {line}" for line in body]
                + ["    });"]
            )
        if when:
            # Shown only while it means something: `shading.gamma` with
            # `srgb_mode` "linear". A field of another group is named with its group:
            # `shadows.second_depth` with `light.sun_as_point == false`.
            return [f"    if {condition(path, when)} {{"] + [f"    {line}" for line in lines] + ["    }"]
        return lines

    if rust == "bool":
        return row([path], toggle=True)

    if choices is not None:
        # The values that mean something and no others: a slider over
        # `shading.msaa`'s 1..=8 offered 3, 5, 6 and 7, which no GPU has.
        if rust not in ("u32", "usize"):
            raise SystemExit(f"{path}: `:choices:` is for integers, not {rust}")
        pairs = []
        for item in choices.split(","):
            value, _, meaning = item.partition("=")
            pairs.append((value.strip(), meaning.strip()))
        # Each value shown as it is, what it means on hover. A value set from
        # a script that is not on the list is shown too, and kept: the panel
        # never changes a setting by being drawn.
        lines = [
            f'widgets::ComboBox::from_id_salt("{path}")',
            f"    .selected_text({path}.to_string())",
            "    .show_ui(ui, |ui| {",
        ]
        for v, meaning in pairs:
            tip = f'.on_hover_text("{meaning}")' if meaning else ""
            lines.append(f'        widgets::choice(ui, &mut {path}, {v}, "{v}"){tip};')
        lines += ["    });"]
        return row(lines)

    if rust in ("u32", "usize", "f32", "f64", "Float"):
        if rng:
            # Clamped on edits only: egui's default clamps the value it is
            # shown with, so opening a section rewrote whatever a script had
            # set outside the range -- the colour bar's 320-pixel length
            # became 1, and the bar vanished, when "Data colouring" opened.
            log = ".logarithmic(true)" if marker(doc, "log") is not None else ""
            return row([f"ui.add(widgets::Slider::new(&mut {path}, {rng}){log})"])
        speed = step or ("0.01" if rust in ("f32", "f64", "Float") else "1.0")
        return row([f"widgets::number(ui, &mut {path}, |d| d.speed({speed}))"])

    if rust == "Option<bool>":
        # One choice of three, not a box that brings a second: ticked, the
        # first set `Some(true)` and showed another box for the value, whose
        # `false` often looked like `None` -- "a second box that does nothing".
        return row([
            f'widgets::ComboBox::from_id_salt("{path}")',
            f'    .selected_text(match {path} {{ None => "auto", Some(true) => "yes", Some(false) => "no" }})',
            "    .show_ui(ui, |ui| {",
            f'        widgets::choice(ui, &mut {path}, None, "auto");',
            f'        widgets::choice(ui, &mut {path}, Some(true), "yes");',
            f'        widgets::choice(ui, &mut {path}, Some(false), "no");',
            "    });",
        ])

    if rust in ("Option<f32>", "Option<Float>"):
        # Ticked, a value; unticked, `None`, and the field beside it gone.
        some = f"Some({marker(doc, 'some') or '0.0'})"
        value = f"widgets::number(ui, v, |d| d.speed({step or '1e-6'}));"
        return row([
            f"let mut on = {path}.is_some();",
            'if widgets::checkbox(ui, &mut on, "").changed() {',
            f"    {path} = if on {{ {some} }} else {{ None }};",
            "}",
            f"if let Some(v) = {path}.as_mut() {{",
            f"    {value}",
            "}",
        ])

    if rust == "String":
        return row([f"widgets::text_field(ui, egui::TextEdit::singleline(&mut {path}).desired_width(f32::INFINITY))"])

    if rust == "wgpu::Color":
        return row([
            f"let mut rgba = [{path}.r as f32, {path}.g as f32,",
            f"                {path}.b as f32, {path}.a as f32];",
            "if widgets::color_rgba(ui, &mut rgba).changed() {",
            f"    {path} = wgpu::Color {{",
            "        r: rgba[0] as f64, g: rgba[1] as f64,",
            "        b: rgba[2] as f64, a: rgba[3] as f64,",
            "    };",
            "}",
        ])

    # Through a copy, kept only when the button says it changed: egui's colour
    # button goes to HSV and back and writes the result every frame, so a
    # section shown moved 0.0147 to 0.014699999 -- the panel changing what a
    # script set, as `wgpu::Color` above already avoids.
    if rust == "[f32; 3]":
        return row([
            f"let mut rgb = {path};",
            "if widgets::color_rgb(ui, &mut rgb).changed() {",
            f"    {path} = rgb;",
            "}",
        ])

    if rust == "[f32; 4]":
        return row([
            f"let mut rgba = {path};",
            "if widgets::color_rgba(ui, &mut rgba).changed() {",
            f"    {path} = rgba;",
            "}",
        ])

    if (vs := variants(rust)) is not None:
        ty = rust.split("::")[-1]
        use = "crate::app::axes::AxesStyle" if ty == "AxesStyle" else f"crate::app::config::{ty}"
        lines = [
            f'widgets::ComboBox::from_id_salt("{path}")',
            f"    .selected_text(format!(\"{{:?}}\", {path}))",
            "    .show_ui(ui, |ui| {",
        ]
        for v, tip in vs:
            on_hover = f'.on_hover_text("{tip}")' if tip else ""
            lines.append(f'        widgets::choice(ui, &mut {path}, {use}::{v}, "{v}"){on_hover};')
        lines += ["    });"]
        return row(lines)

    return row([f'ui.label(egui::RichText::new("set from a script").weak())'])


def sections(members):
    """AppConfig's fields, split at each `:section:` marker: [(name, [(field, rust, doc)])]."""
    out = []
    for name, rust, doc in members:
        title = marker(doc, "section")
        if title is not None:
            out.append((title, []))
        if not out:
            # A field with no widget has no section to be in.
            if marker(doc, "skip") is not None:
                continue
            raise SystemExit(f"AppConfig.{name}: before the first `:section:` marker")
        out[-1][1].append((name, rust, doc))
    return out


def groups(src: str):
    """-> [(field, rust_type, title, [(name, rust, doc)])] for every sub-struct of Config."""
    out = []
    for gfield, gtype, _ in fields("Config", src):
        members = fields(gtype, src)
        if not members:
            raise SystemExit(f"Config.{gfield}: {gtype} has no fields in config.rs")
        out.append((gfield, gtype, TITLES.get(gfield, gfield.capitalize()), members))
    return out


def main() -> int:
    src = SOURCE.read_text(encoding="utf-8")
    out = [
        "// Generated by tools/gen_config_panel.py -- do not edit by hand.",
        "//",
        "// Regenerate after changing `Config`:  python tools/gen_config_panel.py",
        "",
        "use crate::app::config::{AppConfig, Config};",
        "use super::widgets::{self, setting};",
        "",
    ]
    fns = []
    GROUPS.update(gfield for gfield, _, _ in fields("Config", src))
    for gfield, _, title, members in groups(src):
        fn = f"group_{gfield}"
        fns.append((fn, title))
        out.append(f"/// `config.{gfield}` -- {title}.")
        out.append(f"pub fn {fn}(ui: &mut egui::Ui, c: &mut Config) {{")
        for name, rust, doc in members:
            out += widget(f"c.{gfield}.{name}", name, rust, doc)
        out.append("}")
        out.append("")
    for title, members in sections(fields("AppConfig", src)):
        fn = "app_" + re.sub(r"\W+", "_", title.lower()).strip("_")
        fns.append((fn, title))
        out.append(f"/// `app.config` -- {title}.")
        out.append(f"pub fn {fn}(ui: &mut egui::Ui, a: &mut AppConfig) {{")
        for name, rust, doc in members:
            out += widget(f"a.{name}", name, rust, doc)
        out.append("}")
        out.append("")
    text = "\n".join(out) + "\n"

    if "--check" in sys.argv:
        current = TARGET.read_text(encoding="utf-8") if TARGET.exists() else ""
        if current != text:
            print("config panel is out of date; run python tools/gen_config_panel.py")
            return 1
        print("config panel is current")
        return 0

    TARGET.write_text(text, encoding="utf-8")
    n = text.count("setting(ui,")
    print(f"wrote {TARGET.relative_to(ROOT)}: {len(fns)} functions, ~{n} rows")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
