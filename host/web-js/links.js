// A link's `rel` and `target` as its bound `href`, `rel` or `target` change (element.rs `props_of`, `link_rel`,
// `leaves_app`; LLP 1141.002 D1), which rt.js reaches through `useLinks`. The compiler installs it only for a plan
// with such a binding: a static link's the template wrote whole (element.rs `props_of`), and nothing here would
// change them (LLP 1047.002 D1).
import { authoredHref, leavesApp, writeLinkHref } from "../web/navigation/urls.js";
const relTokens = v => (v ?? "").split(/[ \t\n\f\r]+/).filter(Boolean);

/** A link made or adopted from its template. `attrs` has the author's own `rel` and `target` where the link binds any
 * of the three (style.rs), and what `props_of` wrote where it binds none, which `written` writes again unchanged. An
 * adopted link already has what its page was rendered with: `later` runs once its bound props have their first values,
 * and nothing is written before. */
function made(e, attrs, later) {
  e.$rel = attrs.rel; e.$target = attrs.target;
  if (later) { e.$adopting = true; later(() => { e.$adopting = false; written(e); }); } else written(e);
}

/** A bound `rel`, `target` or `href`, which tree.js `P` leaves to this. A tab's `rel` names its kind to the platform
 * and is no attribute (element.rs `props_of`), so the template has none (commands.rs) and a bound one is not kept.
 * `role` is the `role="link"` the link's author wrote (commands.rs `link_role`). An `a` has that role only with an
 * `href` (HTML-AAM), so a link with none is given it where it has no role, and one given an `href` loses only that
 * role: a role the page gave the link is neither written over nor removed. A menu takes back the role it gave a row
 * for its `href` in an observer (menu-rows.js `menuItem`), so the link is read again after the observers. */
function prop(e, name, v, role, authored = v) {
  if (name === "href") {
    writeLinkHref(e, authored, v);
    const give = () => { if (!e.hasAttribute("href") && !e.hasAttribute("role")) e.setAttribute("role", role); };
    if (role && !e.hasAttribute("href")) { give(); queueMicrotask(give); }
    else if (role && e.getAttribute("role") === role) e.removeAttribute("role");
  }
  else if (name !== "rel" || e.getAttribute("role") !== "tab") e["$" + name] = v;
  written(e);
}

/** A link's `target` and `rel`, each written only where it differs (element.rs `props_of`). An authored `target` is
 * written as it is, except that a name starting with `_` that is not one of HTML's keywords is `_blank`, a window with
 * no name (LLP 1030.004 D1); with none, a link to an absolute URL leaves the app in a new browsing context (element.rs
 * `leaves_app`; chat F11). The `rel` is the author's, then the tokens its target needs that they lack, compared ASCII
 * case-insensitively (`link_rel`): `noopener` for a new browsing context, and `external` before it for the one an
 * absolute URL opens by default. A target that needs none leaves the author's `rel` as written. */
function written(e) {
  if (e.$adopting) return;
  let target = e.$target, rel = e.$rel, need = [];
  if (target != null) { if (/^_(?!(blank|self|parent|top)$)/i.test(target)) target = "_blank"; if (/^_blank$/i.test(target)) need = ["noopener"]; }
  else if (leavesApp(authoredHref(e))) { target = "_blank"; need = ["external", "noopener"]; }
  if (need.length) { const own = relTokens(rel); rel = own.concat(need.filter(t => !own.some(o => o.toLowerCase() === t))).join(" "); }
  for (const [name, v] of [["target", target], ["rel", rel]])
    if (v == null) e.removeAttribute(name); else if (e.getAttribute(name) !== v) e.setAttribute(name, v);
}

export const linkUse = () => ({ made, prop });
