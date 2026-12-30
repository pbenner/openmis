"""Actual keyboard entry, focus and 200 percent rendering in both graphical clients."""

from collaboration_native import path, second_writer
from forms_browser import NOTES, SCORE
from forms_fixture import prepare
from ui_actions import button, label, search_ready, submit
from ui_keyboard import Keyboard
from ui_records import reconcile, record_route


def run(fixture, client, connected):
    page, checks = connected.page, {}
    keyboard = Keyboard(page)
    data = prepare(fixture, client)
    search_ready(page, client)

    def check(name, observed):
        assert observed, name
        checks[name] = {"passed": True, "observation": observed}

    page.goto("/records/objects/create")
    keyboard.enter(label("Exact type code"), "FORMS_SPECIMEN")
    keyboard.activate(button("Load type"))
    page.visible({"css": ".record-editor"})
    keyboard.select(label("Place record in"), "space")
    keyboard.select(label("Accessible destination"), data["space"]["id"])
    notes = "Keyboard · Größe\n測定"
    keyboard.enter(label(NOTES), notes)
    keyboard.activate(button("Save record"))
    page.wait(
        lambda: page.evaluate("return document.activeElement?.id==='record-errors'"),
        "Required-input errors did not receive focus",
    )
    check("error_summary_focus", True)
    keyboard.activate({"css": "#record-errors a", "index": 0})
    assert page.evaluate("return document.activeElement.id.startsWith('record-property-')")
    keyboard.enter(label(SCORE), "9007199254740993")
    associations = page.evaluate("""
return [...document.querySelectorAll('.record-editor input,.record-editor textarea,.record-editor select')]
 .map(e=>({label:e.labels.length>0,help:(e.getAttribute('aria-describedby')||'').split(' ').filter(Boolean).every(id=>!!document.getElementById(id))}));
""")
    check("label_association", associations and all(a["label"] and a["help"] for a in associations))
    page.evaluate("document.documentElement.style.zoom='2'")
    keyboard.focus(label(SCORE))
    page.key("\ue004")
    outline = page.evaluate(
        "const e=document.activeElement,s=getComputedStyle(e); return {style:s.outlineStyle,width:parseFloat(s.outlineWidth)}"
    )
    check("visible_focus", outline["style"] != "none" and outline["width"] > 0)
    check(
        "long_label_wrapping",
        page.evaluate(
            "const e=document.querySelector('[data-property=FORMS_SCORE] .record-value-label');return e.getBoundingClientRect().height>parseFloat(getComputedStyle(e).lineHeight)*1.5"
        ),
    )
    geometry = page.evaluate("""
return {scale:getComputedStyle(document.documentElement).zoom,
 clipped_controls:[...document.querySelectorAll('.record-editor input,.record-editor textarea,.record-editor select,.record-editor button')].filter(e=>{let r=e.getBoundingClientRect();return r.width && (r.left < -2 || r.right > innerWidth+2)}).length,
 horizontal_page_scroll:document.documentElement.scrollWidth>innerWidth+2};
""")
    assert geometry == {"scale": "2", "clipped_controls": 0, "horizontal_page_scroll": False}
    checks["zoom"] = geometry
    completed = submit(page, fixture, client, activate=keyboard.activate)
    record = client.get(path(completed["result"]["value"]))
    check("keyboard_create", record == completed["result"]["value"])
    check("unicode_values", record["properties"]["FORMS_NOTES"]["value"] == notes)
    page.screenshot(fixture.root / "keyboard-zoom-create.png")
    # Canvas samples compare actual font rendering, including CJK characters, to
    # fallback replacement boxes. The complete form screenshot remains evidence.
    glyphs = page.evaluate("""
const canvas=document.createElement('canvas');canvas.width=80;canvas.height=80;
const context=canvas.getContext('2d');context.font='48px '+getComputedStyle(document.body).fontFamily;
const render=text=>{context.clearRect(0,0,80,80);context.fillText(text,2,58);return canvas.toDataURL();};
const boxes=['\\uFFFD','\\u25A1','\\u{10FFFF}'].map(render);
return [...'Größe測定'].map(character=>({character,visible:render(character)!==render(' '),replacement:boxes.includes(render(character))}));
""")
    check("unicode_glyphs", all(g["visible"] and not g["replacement"] for g in glyphs))
    checks["unicode_glyphs"]["rendered_samples"] = glyphs
    page.evaluate("document.documentElement.style.zoom='1'")
    page.goto(record_route(record, True))
    keyboard.enter(label(SCORE), "12")
    completed = submit(page, fixture, client, activate=keyboard.activate)
    record = client.get(path(record))
    check(
        "keyboard_edit",
        record == completed["result"]["value"]
        and record["properties"]["FORMS_SCORE"]["value"] == "12",
    )
    with second_writer(fixture, {"forms": data}) as other:
        record, evidence = reconcile(
            page, fixture, client, other, record, activate=keyboard.activate, enter=keyboard.enter
        )
    check("keyboard_reconcile", record["properties"]["FORMS_SCORE"]["value"] == "9007199254741011")
    checks["keyboard_reconcile"].update(evidence)
    page.screenshot(fixture.root / "keyboard-reconciliation.png")
    checks["all_accessibility_workflows_verified"] = True
    return checks
