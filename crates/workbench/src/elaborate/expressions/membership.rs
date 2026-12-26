use super::{Context, Lowerer, Typed, core, input, kids, name, unwrap_expression};
use crate::DiagnosticKind;
use crate::elaborate::types::Ty;
use model_workbench_syntax::Node;

impl Lowerer<'_, '_> {
    pub(super) fn membership(
        &mut self,
        a: Node<'_>,
        b: Node<'_>,
        cx: &Context,
    ) -> Result<Typed, crate::Diagnostic> {
        use core::Expr as E;
        let (collection, ty) = match self.lower(b, None, cx) {
            Ok(typed) => typed,
            Err(first) if first.kind != DiagnosticKind::Cutoff => match self.lower(a, None, cx) {
                Ok((_, item)) => self.lower(b, Some(&Ty::Set(Box::new(item))), cx)?,
                Err(second) if second.kind == DiagnosticKind::Cutoff => return Err(second),
                Err(_) => return Err(first),
            },
            Err(error) => return Err(error),
        };
        let (Ty::Set(item) | Ty::Seq(item, _)) = ty else {
            return Err(input(b, "membership requires a set or sequence"));
        };
        let (element, _) = self.lower(a, Some(&item), cx).map_err(|mut diagnostic| {
            if diagnostic.kind == DiagnosticKind::Input && starts_with_not(a) {
                diagnostic.message.push_str(
                    ". `not` binds before `in`. To negate membership, use `not (item in collection)`",
                );
            }
            diagnostic
        })?;
        Ok((
            E::Contains(Box::new(collection), Box::new(element)),
            Ty::Bool,
        ))
    }
}

fn starts_with_not(mut node: Node<'_>) -> bool {
    while let Some(inner) = unwrap_expression(node) {
        node = inner;
    }
    name(node) == "prefix" && kids(node).len() == 2
}
