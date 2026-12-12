// A List's rows on the JS target: each kept in a semantic list item (navigation.js `listItem`), whose role follows the
// row's own and its owner's. Imported by an app's module only when its plan has a List (exact-web-js `commands.rs`,
// LLP 1047.002 D1); tree.js reaches it through `Hooks.listItem` and `Hooks.listRoles`.
import { listItem, syncListItemRoles } from './navigation.js';
import { Hooks } from './rt.js';

const HOST_HELPER = Symbol.for('exact.hostHelper');
Hooks.listItem = (el, owner) => {
  const w = listItem(el, owner);
  if (w && w !== el) w[HOST_HELPER] = true;
  return w;
};
Hooks.listRoles = syncListItemRoles;
