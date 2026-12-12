//! Read-only lookups in an unmounted row, using its template and current data.
use super::{sites::Site, Em};
use crate::code::{self, Frame, Scope};
use crate::hoist::mark;
use exact_kernel::{NodeType, PropId, StyleId};
use exact_plan::{BindingKind, EventKind, NodesId, RegionKind};

impl Em<'_> {
    pub(super) fn logical_children(
        &mut self,
        sites: &[Site],
        scope: &Scope,
        reveal: bool,
    ) -> Result<String, String> {
        debug_assert!(scope.capture);
        let mut children = Vec::new();
        for site in sites {
            children.push(match *site {
                Site::Node(i) => {
                    let panel = (reveal && self.panels.binary_search(&NodesId(i)).is_ok())
                        .then(|| self.uses.rt("panelBuildsNow"));
                    if self.virtualized(i)? {
                        // A nested collection owns its selection and copy (LLP 1070 §11).
                        let id = super::answers::property(self.plan, i, PropId::Id);
                        if let (true, Some(id)) = (reveal, id) {
                            let id = code::called_expression(
                                self.binding_value(i, "{}", &id, scope, false)?,
                            );
                            let (_, region) = self.collection_region(i)?;
                            let subject = self.subject(region, scope, None)?;
                            let mut inner = scope.clone();
                            inner.frames.push(self.each_frame(exact_plan::RegionsId(region)));
                            let (key, _) = self.each_key(region, &inner)?;
                            let gate = panel.map_or(String::new(), |f| format!("{f}()&&"));
                            children.push(format!(
                                "($id,$inspect)=>{gate}({id})===$id?$inspect({subject},{key}):void 0"
                            ));
                        } else if reveal {
                            children.push("null".into()); // An anonymous list still makes its outer list a candidate.
                        }
                        continue;
                    }
                    let descendants =
                        self.logical_children(self.sites.of_node(i), scope, reveal)?;
                    if reveal {
                        children.extend((descendants != "[]").then(|| match panel {
                            Some(f) => format!("...({f}()?{descendants}:[])"),
                            None => format!("...{descendants}"),
                        }));
                        continue;
                    }
                    let node = self.plan.node(NodesId(i));
                    let kind = match node.node_type {
                        t if t == NodeType::Text as u8 => 1,
                        t if t == NodeType::Image as u8 => 2,
                        _ => 0,
                    };
                    let mut props = Vec::new();
                    if [NodeType::Pressable as u8, NodeType::Control as u8]
                        .contains(&node.node_type)
                        || node
                            .handlers
                            .iter()
                            .any(|h| self.plan.handler(h).event == EventKind::Press)
                    {
                        props.push("control:true".into());
                    }
                    for b in node.bindings.iter().map(|b| self.plan.binding(b)) {
                        let name = match b.kind {
                            BindingKind::Style if b.id == StyleId::Display as u16 => "display",
                            BindingKind::Style if b.id == StyleId::UserSelect as u16 => "select",
                            BindingKind::Style if b.id == StyleId::Visibility as u16 => {
                                "visibility"
                            }
                            BindingKind::Prop if b.id == PropId::Inert as u16 => "inert",
                            BindingKind::Prop if b.id == PropId::AccessibilityRole as u16 => "role",
                            BindingKind::Prop if b.id == PropId::Text as u16 && kind == 1 => "text",
                            BindingKind::Prop
                                if b.id == PropId::AccessibilityLabel as u16 && kind == 2 =>
                            {
                                "text"
                            }
                            _ => continue,
                        };
                        // Logical text has its own item and match bindings outside the DOM mount.
                        let f = self.binding_value(i, "{}", &b, scope, false)?;
                        let value =
                            code::called_expression(self.status_read(i, "{}", &b, scope, f));
                        props.push(format!("{name}:{value}"));
                    }
                    format!("[{kind},{{{}}},{descendants}]", props.join(","))
                }
                Site::Region(r) => {
                    let row = &self.plan.regions[r as usize];
                    let arm_depth = self.mount_templates.scope_depth + 1;
                    let item_decl = code::binder_decl(arm_depth, "i", "");
                    let index_decl = code::binder_decl(arm_depth, "x", "");
                    let bound_decl = code::binder_decl(arm_depth, "b", "");
                    let mut bodies = Vec::new();
                    for (k, arm) in row.arms.iter().map(|a| a.0).enumerate() {
                        let mut inner = scope.clone();
                        inner.frames.push(match row.kind {
                            RegionKind::Each => self.each_frame(exact_plan::RegionsId(r)),
                            RegionKind::Match if k == 0 => Frame {
                                bound: Some("b".into()),
                                depth: arm_depth,
                                ..Frame::default()
                            },
                            _ => Frame::default(),
                        });
                        let decl = self.owned(arm, &format!("$t{arm}"), &mut inner, None)?;
                        self.mount_templates.scope_depth += 1;
                        let children =
                            self.logical_children(self.sites.of_arm(arm), &inner, reveal);
                        self.mount_templates.scope_depth -= 1;
                        let children = children?;
                        bodies.push(if reveal && children == "[]" {
                            "return [];".into()
                        } else {
                            format!("{decl}return {children};")
                        });
                    }
                    if reveal && bodies.iter().all(|body| body == "return [];") {
                        continue;
                    }
                    let subject = code::called_expression(self.subject(r, scope, None)?);
                    let other = || bodies.get(1).cloned().unwrap_or("return [];".into());
                    // Each region's function is marked to be lifted, as its
                    // mount's arms are (hoist.rs).
                    let value = match row.kind {
                        RegionKind::Each => format!(
                            "({subject}).flatMap(($i,$x)=>{{{}}})",
                            mark(&format!(
                                "const {item_decl}=()=>$i,{index_decl}=()=>$x;{}",
                                bodies[0]
                            ))
                        ),
                        RegionKind::When => format!(
                            "(()=>{{{}}})()",
                            mark(&format!("if({subject}){{{}}}{} ", bodies[0], other()))
                        ),
                        RegionKind::Match => format!(
                            "(($b)=>{{{}}})({subject})",
                            mark(&format!(
                                "if($b!==null){{const {bound_decl}=()=>$b;{}}}{} ",
                                bodies[0],
                                other()
                            ))
                        ),
                    };
                    format!("...{value}")
                }
            });
        }
        Ok(format!("[{}]", children.join(",")))
    }
}
