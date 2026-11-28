"""Writes the StructureCraft UI icons (32 x 32 grid) to assets/icons/ui.

Usage: python tools/make_icons.py <repo root>. Review with
STCAD_ICON_SHEET=sheet.png cargo test -p ui-shell icon_sheet
"""
import os
import sys

S = 'fill="#fff" fill-opacity=".2"'   # soft fill (tint layer)
D = 'fill="#fff" stroke="none"'        # solid dot (ink layer)

ICONS = {
    "new": f'<path d="M8 4h11l6 6v18H8z" {S}/><path d="M19 4v6h6"/>',
    "open": f'<path d="M4 25V7h8l3 3h11v4"/><path d="M4 25l4-11h21l-4 11z" {S}/>',
    "save-as": f'<path d="M5 7a2 2 0 0 1 2-2h15l5 5v15a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2z" {S}/>'
               '<path d="M10 5v6h10V5"/><path d="M10 27v-8h12v8"/>',
    "undo": '<path d="M10 12h11a6 6 0 0 1 0 12h-9"/><path d="M14 7l-5 5 5 5"/>',
    "redo": '<path d="M22 12H11a6 6 0 0 0 0 12h9"/><path d="M18 7l5 5-5 5"/>',
    "delete": f'<path d="M5 9h22"/><path d="M12 9V5h8v4"/><path d="M8 9l1.5 18h13L24 9" {S}/>'
              '<path d="M13.5 14v8M18.5 14v8"/>',
    "search": f'<circle cx="14" cy="14" r="8" {S}/><path d="M20 20l7 7"/>',
    "level": f'<path d="M3 12l7-5h19l-7 5z" {S}/><path d="M3 25l7-5h19l-7 5z" {S}/>',
    "beam": f'<rect x="3" y="10" width="26" height="7" rx=".5" {S}/><path d="M7 17l-3.5 6h7zM25 17l-3.5 6h7z"/>',
    "column": f'<rect x="11" y="6" width="10" height="20" rx=".5" {S}/><path d="M6 26h20M8 6h16"/>',
    "brace": f'<path d="M6 6h20L6 26z" {S} stroke="none"/><path d="M6 26V6h20v20M6 26L26 6M3 26h26"/>',
    "load": f'<path d="M4 4h24M8 4v9M16 4v9M24 4v9"/>'
            '<path d="M5.5 10.5L8 13l2.5-2.5M13.5 10.5L16 13l2.5-2.5M21.5 10.5L24 13l2.5-2.5"/>'
            f'<rect x="4" y="18" width="24" height="6" rx=".5" {S}/>',
    "analyze": f'<path d="M4 9Q16 33 28 9z" {S}/><path d="M3 9h26M10 9v8M16 9v12M22 9v8"/>',
    "check-steel": '<path d="M3 5h12M3 22h12M9 5v17"/><path d="M17 21.5l4 4.5 8-9.5"/>'
                   f'<path d="M3 5h12v17H3z" {S} stroke="none"/>',
    "check-concrete": f'<rect x="3" y="5" width="12" height="17" rx=".5" {S}/>'
                      f'<circle cx="6.5" cy="8.5" r="1.4" {D}/><circle cx="11.5" cy="8.5" r="1.4" {D}/>'
                      f'<circle cx="6.5" cy="18.5" r="1.4" {D}/><circle cx="11.5" cy="18.5" r="1.4" {D}/>'
                      '<path d="M17 21.5l4 4.5 8-9.5"/>',
    "validate": f'<path d="M16 4l13 23H3z" {S}/><path d="M16 12v7"/><circle cx="16" cy="23" r="1.4" {D}/>',
    "utilization": f'<path d="M4 23a12 12 0 0 1 24 0z" {S} stroke="none"/><path d="M4 23a12 12 0 0 1 24 0"/>'
                   f'<path d="M16 23l6-8"/><circle cx="16" cy="23" r="2" {D}/><path d="M3 27h26"/>',
    "material": f'<rect x="4" y="4" width="14" height="14" rx="2" {S}/><rect x="14" y="14" width="14" height="14" rx="2"/>',
    "view-iso": f'<path d="M16 4l11 6-11 6-11-6z" {S}/><path d="M5 10v12l11 6 11-6V10M16 16v12"/>'
                '<path d="M16 4l11 6-11 6-11-6z"/>',
    "view-front": f'<path d="M4 13h14v14H4z" {S}/><path d="M4 13l9-9h14v14l-9 9M18 13l9-9"/>',
    "view-side": f'<path d="M18 13l9-9v14l-9 9z" {S}/><path d="M4 13h14v14H4zM4 13l9-9h14v14l-9 9M18 13l9-9"/>',
    "view-top": f'<path d="M4 13l9-9h14l-9 9z" {S}/><path d="M4 13h14v14H4zM4 13l9-9h14v14l-9 9M18 13l9-9"/>',
    "zoom-fit": f'<path d="M4 11V4h7M21 4h7v7M28 21v7h-7M11 28H4v-7"/><rect x="10" y="10" width="12" height="12" rx="1" {S}/>',
    "grid": f'<rect x="4" y="4" width="24" height="24" rx="2"/><path d="M16 4v24M4 16h24"/>',
    "labels": f'<path d="M17 4h9a2 2 0 0 1 2 2v9L15 28 4 17z" {S}/><circle cx="22" cy="10" r="2"/>',
    "agent": f'<rect x="6" y="10" width="20" height="15" rx="4" {S}/><path d="M16 10V6M3 15v5M29 15v5"/>'
             f'<circle cx="16" cy="4.5" r="1.5" {D}/><circle cx="12" cy="17.5" r="2" {D}/><circle cx="20" cy="17.5" r="2" {D}/>',
    "connect": f'<path d="M7 10h18v4a9 9 0 0 1-18 0z" {S}/><path d="M11 4v6M21 4v6M16 23v5"/>',
    "history": f'<circle cx="16" cy="16" r="11" {S}/><path d="M16 10v6l4 3"/>',
    "settings": f'<circle cx="16" cy="16" r="7" {S}/><circle cx="16" cy="16" r="3"/>'
                '<path d="M16 3v4M16 25v4M3 16h4M25 16h4M6.8 6.8l2.8 2.8M22.4 22.4l2.8 2.8M6.8 25.2l2.8-2.8M22.4 9.6l2.8-2.8"/>',
    "language": f'<circle cx="16" cy="16" r="12" {S}/><ellipse cx="16" cy="16" rx="5" ry="12"/><path d="M4 16h24"/>',
    "units": f'<path d="M3 22L22 3l7 7-19 19z" {S}/><path d="M8 17l2.5 2.5M12 13l3.5 3.5M16 9l2.5 2.5"/>',
    "help": f'<circle cx="16" cy="16" r="12" {S}/>'
            '<path d="M12.5 12.5a3.5 3.5 0 1 1 5 3.2c-1 .5-1.5 1.2-1.5 2.3v.8"/>'
            f'<circle cx="16" cy="22.5" r="1.4" {D}/>',
    "diagram-moment": f'<path d="M4 8Q16 32 28 8z" {S}/><path d="M3 8h26"/>',
    "diagram-shear": f'<path d="M4 16h12V7H4zM16 16h12v9H16z" {S} stroke="none"/><path d="M3 16h26M4 16V7h12v18h12v-9"/>',
    "diagram-axial": f'<rect x="13" y="4" width="6" height="24" rx=".5" {S}/><path d="M9 4v24M9 4h4M9 28h4"/>',
    "select-similar": f'<rect x="4" y="4" width="10" height="10" rx="1.5" {S}/><rect x="18" y="4" width="10" height="10" rx="1.5" {S}/>'
                      f'<rect x="4" y="18" width="10" height="10" rx="1.5" {S}/><rect x="18" y="18" width="10" height="10" rx="1.5" stroke-dasharray="2 2.5"/>',
    "select-clear": '<path d="M5 5h6M5 5v6M27 5h-6M27 5v6M5 27h6M5 27v-6M27 27h-6M27 27v-6"/><path d="M12 12l8 8M20 12l-8 8"/>',
    "plan-view": f'<rect x="5" y="5" width="22" height="22" rx="1" {S}/>'
                 f'<rect x="3.5" y="3.5" width="5" height="5" {D}/><rect x="23.5" y="3.5" width="5" height="5" {D}/>'
                 f'<rect x="3.5" y="23.5" width="5" height="5" {D}/><rect x="23.5" y="23.5" width="5" height="5" {D}/>',
    "elevation-view": f'<rect x="8" y="9" width="16" height="18" {S} stroke="none"/><path d="M8 27V9h16v18M3 27h26"/>'
                      '<path d="M3 9h3M26 9h3"/>',
    "axes": '<path d="M10 11v18M22 11v18" stroke-dasharray="5 3"/><circle cx="10" cy="6.5" r="4"/><circle cx="22" cy="6.5" r="4"/>',
    "report": f'<path d="M7 3h12l6 6v20H7z" {S}/><path d="M19 3v6h6M11 15h10M11 19h10M11 23h6"/>',
    "export": f'<path d="M6 4h12l6 6v8" {S}/><path d="M18 4v6h6M6 4v24h12"/><path d="M16 23h13M25 19l4 4-4 4"/>',
    "example": f'<rect x="7" y="8" width="18" height="5" rx=".5" {S}/><path d="M7 28V13M25 28V13M3 28h26"/>',
}

HEAD = ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" fill="none" stroke="#fff" '
        'stroke-width="2" stroke-linecap="round" stroke-linejoin="round">')

out = os.path.join(sys.argv[1], "assets", "icons", "ui")
os.makedirs(out, exist_ok=True)
for name, body in ICONS.items():
    with open(os.path.join(out, name + ".svg"), "w", encoding="utf-8", newline="\n") as f:
        f.write(HEAD + body + "</svg>\n")
print(len(ICONS), "icons")
