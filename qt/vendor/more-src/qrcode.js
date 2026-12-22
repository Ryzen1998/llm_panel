// Two libraries are called QRCode: `QRCode.toCanvas(…)` (this package) and `new QRCode(element, {text, width})`
// (qrcodejs, which most pages use). This is the first, and takes the second's calls.
const Q = require("qrcode");
function QRCode(el, o) {
  this.el = typeof el === "string" ? document.getElementById(el) : el;
  this.o = Object.assign({ width: 256, height: 256, colorDark: "#000000", colorLight: "#ffffff", correctLevel: "H" }, typeof o === "string" ? { text: o } : o);
  if (this.o.text) this.makeCode(this.o.text);
}
QRCode.prototype.makeCode = function (text) {
  const canvas = document.createElement("canvas"), o = this.o;
  this.clear();
  this.el.appendChild(canvas);
  Q.toCanvas(canvas, String(text), { width: o.width, margin: 0, errorCorrectionLevel: o.correctLevel, color: { dark: o.colorDark, light: o.colorLight } }, e => { if (e) console.error(e); });
};
QRCode.prototype.clear = function () { this.el.replaceChildren(); };
QRCode.CorrectLevel = { L: "L", M: "M", Q: "Q", H: "H" };
module.exports = Object.assign(QRCode, { create: Q.create, toCanvas: Q.toCanvas, toDataURL: Q.toDataURL, toString: Q.toString });
