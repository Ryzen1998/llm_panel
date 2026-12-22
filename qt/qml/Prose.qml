pragma Singleton
import QtQuick
import LlmPanel

// How the rich text the Rust side writes (qt/src/markdown.rs) gets the design's look.
//
// `look` is what MessageModel.setLook takes: the colours and the code font that markdown.rs puts
// into its HTML. What the look can't say yet is added here as a style sheet set before a block's
// HTML: Qt's rich text reads a <style> element, and an element's own style="" still wins over it.
// So this sheet gives a message its 22 px lines, the headings their sizes, strong words their
// colour and lists their markers, with no change on the Rust side. The day markdown.rs takes these
// from the look (design/system/SPEC.md, section 9, lists them), the sheets go.
QtObject {
    id: prose

    // The theme's colours, taken once when Theme.key says it has changed: bound to Theme's own, each
    // sheet and every message with it would be made again at every colour that changes.
    readonly property var ink: Theme.palettes[Theme.key]

    readonly property string look: JSON.stringify({
        // code that has no colour of its own
        "text": ink.textCode,
        // a quote
        "dim": ink.textDim,
        "link": ink.link,
        // a table's head row
        "codeBg": ink.bg3,
        // inline code
        "codeFg": ink.text,
        // a table's lines
        "border": ink.lineStrong,
        "mono": Theme.monoFamily,
        "syntax": Theme.key
    })

    // A line of a given height. Qt sets the text's baseline at 4/5 of a fixed line.
    function lines(px: int): string {
        return "line-height:" + px + "px; -qt-line-height-type:fixed;";
    }

    // Before a text block: its style sheet.
    readonly property string sheet: "<style>" + rules().join("") + "</style>"

    function rules(): list<string> {
        const text = "color:" + ink.text;
        const r = [];
        r.push("p,li{" + lines(Theme.lineHeightProse) + "}");
        // Qt gives a heading the base size times 2, 1.5, 1.2 or 1 whatever font-size its own
        // style names, so the sheet picks among those: 21, 17 and 14 px
        r.push("h1{font-size:x-large; " + text + "; " + lines(Math.round(28 * Theme.zoom)) + "}");
        r.push("h2{font-size:large; " + text + "; " + lines(Math.round(24 * Theme.zoom)) + "}");
        r.push("h3,h4,h5,h6{font-size:medium; " + text + "; " + lines(Theme.lineHeightProse) + "}");
        r.push("b,strong{" + text + "}");
        // no italic face is bundled: emphasis is the brighter colour, upright
        r.push("i,em{font-style:normal; " + text + "}");
        r.push("code{font-size:" + Theme.monoSize + "px}");
        // an item's colour is its marker's; list() gives the item's words the text's colour back
        r.push("li{color:" + ink.textMuted + "}");
        r.push("ul{list-style-type:square; -qt-list-indent:0; margin-left:" + Math.round(18 * Theme.zoom) + "px}");
        r.push("ol{-qt-list-indent:0; margin-left:" + Math.round(20 * Theme.zoom) + "px}");
        r.push("td{font-size:" + Theme.fontSize + "px; " + lines(Math.round(18 * Theme.zoom)) + "}");
        return r;
    }

    // Stopgap: markdown.rs draws a table as a grid with a filled head row. The design has a line
    // under each row and a head in small caps, so the table's tags are rewritten here (the cells'
    // alignment is kept). Qt Quick draws no line on one side of a cell, so each cell gets a pixel
    // more room under it and TextBlock lays the lines over the text there (rowEnds says where). It
    // all goes the day the Rust side writes the table this way.
    function table(html: string): string {
        const pad = "padding:" + Theme.space6 + "px " + Theme.space20 + "px " + (Theme.space6 + 1) + "px 0px; ";
        const head = pad + "font-family:'" + Theme.monoFamily + "'; font-size:" + Theme.monoSizeCaps + "px; font-weight:400; text-transform:uppercase; letter-spacing:" + Theme.capsTracking + "px; color:" + ink.textMuted;
        return html.replace(/<table [^>]*>/, "<table border=\"0\" cellspacing=\"0\" cellpadding=\"0\">").replace(/<th align="(\w+)"[^>]*>/g, "<th align=\"$1\" style=\"" + head + "\">").replace(/<td align="(\w+)">/g, "<td align=\"$1\" style=\"" + pad + "\">");
    }

    // Where each row of the table in `edit` ends: the y of its last pixel, for the line under it.
    // In a text document every cell starts with U+FDD0 and the table ends with U+FDD1; the place
    // before the next cell's mark is the end of a cell's last line.
    function rowEnds(edit: TextEdit, columns: int): list<real> {
        const rows = [];
        if (columns < 1)
            return rows;
        const text = edit.getText(0, edit.length);
        const ends = [];
        let from = text.indexOf("\uFDD0");
        while (from >= 0) {
            let to = text.indexOf("\uFDD0", from + 1);
            const next = to;
            if (to < 0)
                to = text.indexOf("\uFDD1", from + 1);
            if (to < 0)
                to = text.length;
            const at = edit.positionToRectangle(to);
            ends.push(at.y + at.height);
            from = next;
        }
        for (let i = 0; i + columns <= ends.length; i += columns)
            rows.push(Math.round(Math.max(...ends.slice(i, i + columns))) + Theme.space6);
        return rows;
    }

    // Where inline code stands in `edit`, a rectangle for each line it takes. The Rust side puts a
    // no-break space on each side of it (markdown.rs, `inline_code`) and nowhere else: they are the
    // chip's padding, and how it's found here.
    function chips(edit: TextEdit): list<rect> {
        const out = [];
        const text = edit.getText(0, edit.length);
        const tall = Math.round(17 * Theme.zoom);
        const add = (a, right) => {
            if (right > a.x)
                out.push(Qt.rect(Math.round(a.x), Math.round(a.y + (a.height - tall) / 2) + 1, Math.round(right - a.x), tall));
        };
        let from = text.indexOf("\u00a0");
        while (from >= 0) {
            const to = text.indexOf("\u00a0", from + 1);
            if (to < 0)
                break;
            const end = edit.positionToRectangle(to + 1);
            let start = edit.positionToRectangle(from);
            if (Math.abs(end.y - start.y) < 1) {
                add(start, end.x);
            } else {
                // it wraps: line by line
                let last = start;
                for (let i = from + 1; i <= to + 1; i++) {
                    const at = i <= to ? edit.positionToRectangle(i) : end;
                    if (at.y - start.y >= 1) {
                        add(start, last.x + Theme.space6);
                        start = at;
                    }
                    last = at;
                }
                add(start, end.x);
            }
            from = text.indexOf("\u00a0", to + 1);
        }
        return out;
    }

    // Stopgap: Qt paints a list's marker in its item's colour, and the design's markers are
    // fainter than the words. The sheet makes every item faint; here each item's own words are
    // wrapped in the text's colour again (not the lists inside it: their items do the same).
    function list(html: string): string {
        const open = "<span style=\"color:" + ink.textProse + "\">";
        const tags = /<(\/?)(li|ul|ol)\b[^>]*>/g;
        // one entry per item we are inside: whether its span is open
        const items = [];
        let out = "";
        let last = 0;
        let m = tags.exec(html);
        while (m !== null) {
            out += html.slice(last, m.index);
            last = tags.lastIndex;
            const top = items.length - 1;
            if (m[2] === "li" && m[1] === "") {
                // the design's items are 2 px apart
                out += m[0].replace("margin-bottom:3px", "margin-bottom:" + Theme.space2 + "px") + open;
                items.push(true);
            } else if (m[2] === "li") {
                if (items.pop())
                    out += "</span>";
                out += m[0];
            } else if (m[1] === "") {
                if (top >= 0 && items[top]) {
                    out += "</span>";
                    items[top] = false;
                }
                out += m[0];
            } else {
                out += m[0];
                if (top >= 0 && !items[top]) {
                    out += open;
                    items[top] = true;
                }
            }
            m = tags.exec(html);
        }
        return out + html.slice(last);
    }

    // Before code: 19 px lines.
    readonly property string codeSheet: "<style>pre{" + lines(Theme.lineHeightCode) + "}</style>"

    // A user's message: their words as written (the Rust side escapes them and marks the line ends).
    function plain(html: string): string {
        return sheet + "<p style=\"margin:0; white-space:pre-wrap\">" + html + "</p>";
    }

    // The end of a list. Asked for a row it hasn't made, a ListView drops all the rows it shows and
    // makes them again, which takes a while for a long one: so it goes to the end of the last row
    // it has first, where it makes the next.
    function toEnd(list: ListView) {
        list.forceLayout();
        for (let i = list.count - 1; i >= 0 && i > list.count - 9; i--) {
            const row = list.itemAtIndex(i);
            if (!row)
                continue;
            const y = row.y + row.height - list.height;
            if (i < list.count - 1 && y > list.contentY) {
                list.contentY = y;
                list.forceLayout();
            }
            break;
        }
        list.positionViewAtEnd();
    }

    // Line numbers for code: `first` to `last`, one per line, set like the code beside them.
    function numbers(first: int, last: int): string {
        let s = String(first);
        for (let i = first + 1; i <= last; i++)
            s += "\n" + i;
        return numbered(s);
    }

    function numbered(text: string): string {
        return codeSheet + "<pre align=\"right\" style=\"margin-top:0; margin-bottom:0\">" + text + "</pre>";
    }

    // Stopgap: Backend.highlight (the artifact pane's Code view) doesn't take the look yet: its HTML
    // names the default look's font and text colour and is coloured by the default code theme
    // (base16-ocean.dark). Until the Rust side passes the look on, the font and the colours are
    // swapped here for the design's. That theme has one red for tags, variables and Markdown's
    // lists, so those all come out as the tag colour.
    readonly property var oceanColours: ({
            "c0c5ce": ink.textCode,
            "eff1f5": ink.text,
            "65737e": ink.synComment,
            "bf616a": ink.synKeyword,
            "b48ead": ink.synKeyword,
            "d08770": ink.synNumber,
            "ebcb8b": ink.synType,
            "ab7967": ink.synType,
            "a3be8c": ink.synString,
            "96b5b4": ink.synFunction,
            "8fa1b3": ink.synFunction
        })

    function paneCode(html: string): string {
        const swapped = html.replace("font-family:'JetBrains Mono'; color:#e6e6ea", "font-family:'" + Theme.monoFamily + "'; color:" + ink.textCode).replace(/font-style:italic;/g, "").replace(/color:#([0-9a-f]{6});/g, (all, hex) => oceanColours[hex] !== undefined ? "color:" + oceanColours[hex] + ";" : all);
        return codeSheet + swapped;
    }

    // A size as the design writes it: "48 KB", "1.2 MB" ("" when unknown).
    function size(bytes: real): string {
        if (!(bytes > 0))
            return "";
        if (bytes < 1000)
            return Math.round(bytes) + " B";
        if (bytes < 1000 * 1000)
            return Math.max(1, Math.round(bytes / 1000)) + " KB";
        return (bytes / 1000 / 1000).toFixed(1) + " MB";
    }

    // A search result's words, with the words searched for (in <b>, from the Rust side) marked
    // as the palette marks them: accent on its soft tint.
    function marked(html: string, ground: color): string {
        const tint = Qt.tint(ground, ink.accentSoft);
        return html.replace(/<b>/g, "<span style=\"background-color:" + tint + "; color:" + ink.accent + "\">").replace(/<\/b>/g, "</span>");
    }
}
