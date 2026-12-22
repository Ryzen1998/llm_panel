// The built-in Bootstrap is version 5; models still write for 4 (and 3). This gives the attributes
// version 5 reads (`data-toggle` → `data-bs-toggle`); the classes that went are in bootstrap4.css.
(function () {
  "use strict";
  var NAMES = ["toggle", "target", "dismiss", "parent", "ride", "slide", "slide-to", "spy", "offset", "placement", "content", "trigger",
    "container", "backdrop", "keyboard", "interval", "pause", "wrap", "html", "delay", "animation", "autohide", "original-title"];
  var ANY = NAMES.map(function (n) { return "[data-" + n + "]"; }).join();
  var OURS = "[data-toggle], [data-dismiss], [data-ride], [data-slide], [data-slide-to], [data-spy], .modal, .collapse, .carousel, .toast";
  var give = function (el) {
    if (!el.matches(OURS)) return;
    NAMES.forEach(function (n) {
      if (el.hasAttribute("data-" + n) && !el.hasAttribute("data-bs-" + n)) el.setAttribute("data-bs-" + n, el.getAttribute("data-" + n));
    });
  };
  var all = function (root) {
    if (root.nodeType !== 1 && root.nodeType !== 9) return;
    if (root.nodeType === 1 && root.matches(ANY)) give(root);
    root.querySelectorAll(ANY).forEach(give);
  };
  new MutationObserver(function (changes) {
    changes.forEach(function (c) { c.addedNodes.forEach(all); });
  }).observe(document, { childList: true, subtree: true });
})();
