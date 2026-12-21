.pragma library

// Text that comes from outside (an artifact's title or page, the model's chat titles, a name the user
// typed) goes into styled or rich text only through esc(): a Text reading rich text loads what an
// <img> names, from the network too, in LLM Panel's own process, where the artifact's wall
// doesn't reach. Every other Text that shows such a string is Text.PlainText.

function esc(s) {
    return String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

// an address or a path in the mono face, escaped (rich text only: styled text has no font faces)
function mono(s, family, colour) {
    return "<span style=\"font-family:'" + family + "'" + (colour ? ";color:" + colour : "") + "\">" + esc(s) + "</span>";
}
