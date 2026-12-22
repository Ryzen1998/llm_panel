/* LocalLM: clsx joined into one script (qt/vendor/more-src/build.cjs); licences in qt/vendor/licenses */
(function(){var process={env:{NODE_ENV:"production"}},global=globalThis;
var lpJsx={Fragment:globalThis.React&&React.Fragment,jsx:function(t,p,k){return React.createElement(t,k===undefined?p:Object.assign({},p,{key:k}))}};lpJsx.jsxs=lpJsx.jsxDEV=lpJsx.jsx;
var lpChart=globalThis.Chart&&new Proxy({},{get:function(_,k){return k==="__esModule"?true:k==="Chart"||k==="default"?Chart:Chart[k]}});
var done={},all=[function(module,exports,require){const c=require(1);module.exports=Object.assign(c.clsx,{clsx:c.clsx});
},
function(module,exports,require){"use strict";Object.defineProperty(exports,"__esModule",{value:true});exports.clsx=clsx;exports.default=void 0;function r(e){var t,f,n="";if("string"==typeof e||"number"==typeof e)n+=e;else if("object"==typeof e)if(Array.isArray(e)){var o=e.length;for(t=0;t<o;t++)e[t]&&(f=r(e[t]))&&(n&&(n+=" "),n+=f)}else for(f in e)e[f]&&(n&&(n+=" "),n+=f);return n}function clsx(){for(var e,t,f=0,n="",o=arguments.length;f<o;f++)(e=arguments[f])&&(t=r(e))&&(n&&(n+=" "),n+=t);return n}var _default=exports.default=clsx;
}];
function require(i){if(done[i])return done[i].exports;var m=done[i]={exports:{}};all[i].call(m.exports,m,m.exports,require);return m.exports}
globalThis.clsx=require(0);})();
