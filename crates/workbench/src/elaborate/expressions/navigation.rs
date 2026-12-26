use model_workbench_syntax::Node;

use super::{Context, Lowerer, Ty, Typed, core, input, word};
use crate::Diagnostic;

impl Lowerer<'_, '_> {
    pub(super) fn select_field_or_join(
        &mut self,
        left: Node<'_>,
        field: Node<'_>,
        cx: &Context,
    ) -> Result<Typed, Diagnostic> {
        use core::Expr as E;
        let (value, ty) = self.lower(left, None, cx)?;
        if let Ty::Record(label, fields) = ty {
            let (index, (_, ty)) = fields
                .into_iter()
                .enumerate()
                .find(|(_, (label, _))| label == word(field))
                .ok_or_else(|| {
                    input(
                        field,
                        format!("record {label} has no field {}", word(field)),
                    )
                })?;
            return Ok((E::Field(Box::new(value), index), ty));
        }
        let (value, mut left_types) = match ty {
            Ty::Set(item) => (value, columns(*item)),
            item @ (Ty::Atom(_) | Ty::Bool) => {
                (E::MakeSet(item.sort(self.atoms), vec![value]), vec![item])
            }
            _ => {
                return Err(input(
                    field,
                    "dot access requires a record or a relational join",
                ));
            }
        };
        let (right, right_ty) = self.lower(field, None, cx)?;
        let Ty::Set(right_item) = right_ty else {
            return Err(input(
                field,
                "the right side of a relational join must be a set",
            ));
        };
        let left_columns = left_types.len();
        let right_types = columns(*right_item);
        let right_columns = right_types.len();
        let mut suffix = right_types.into_iter();
        if left_types.pop() != suffix.next() {
            return Err(input(field, "relational join columns have different types"));
        }
        left_types.extend(suffix);
        let result = match left_types.len() {
            0 => return Err(input(field, "relational join would have no output columns")),
            1 => left_types.pop().expect("one output column"),
            _ => Ty::Tuple(left_types),
        };
        let result = Ty::Set(Box::new(result));
        result.check_shape(field)?;
        Ok((
            E::Join(
                Box::new(value),
                Box::new(right),
                left_columns,
                right_columns,
            ),
            result,
        ))
    }
}

fn columns(item: Ty) -> Vec<Ty> {
    match item {
        Ty::Tuple(fields) => fields,
        item => vec![item],
    }
}
