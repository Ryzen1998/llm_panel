// react-router-dom. An artifact's address isn't "/", and it can't change it: every browser router keeps its places in
// memory, and starts at "/".
const R = require("react-router-dom");
const memory = p => React.createElement(R.MemoryRouter, { basename: p.basename, future: p.future }, p.children);
module.exports = Object.assign({}, R, {
  BrowserRouter: memory, HashRouter: memory,
  createBrowserRouter: (r, o) => R.createMemoryRouter(r, o && { basename: o.basename, future: o.future }),
  createHashRouter: (r, o) => R.createMemoryRouter(r, o && { basename: o.basename, future: o.future }),
});
