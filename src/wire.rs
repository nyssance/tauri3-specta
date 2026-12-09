//! Normalize standard-library metadata to the JSON representation used by Tauri.
use specta::{
    Type, Types,
    datatype::{DataType, Fields, NamedReferenceType, Primitive, Reference},
};

pub(crate) struct WireTypes {
    original: Types,
    bigints_as_numbers: bool,
    finite_floats: bool,
    number: DataType,
}

impl WireTypes {
    pub(crate) fn new(types: &mut Types, bigints_as_numbers: bool, finite_floats: bool) -> Self {
        let original = types.clone();
        let wire = Self {
            original,
            bigints_as_numbers,
            finite_floats,
            number: specta_typescript::Number::<()>::definition(types),
        };
        types.for_each_named_mut(|ty| {
            if ty.module_path == "serde_json" && ty.name == "Number" {
                ty.ty = Some(wire.number.clone());
            } else if let Some(body) = &mut ty.ty {
                wire.normalize(body);
            }
        });
        wire
    }

    pub(crate) fn normalize(&self, datatype: &mut DataType) {
        if self.bigints_as_numbers
            && matches!(
                datatype,
                DataType::Primitive(
                    Primitive::usize
                        | Primitive::isize
                        | Primitive::u64
                        | Primitive::i64
                        | Primitive::u128
                        | Primitive::i128
                )
            )
        {
            *datatype = DataType::Primitive(Primitive::u32);
            return;
        }
        if self.finite_floats
            && matches!(
                datatype,
                DataType::Primitive(Primitive::f32 | Primitive::f64)
            )
        {
            *datatype = self.number.clone();
            return;
        }
        if let DataType::Reference(Reference::Named(reference)) = datatype
            && let Some(ty) = self.original.get(reference)
            && ty.module_path == "serde_json"
            && ty.name == "Number"
        {
            *datatype = self.number.clone();
            return;
        }
        match datatype {
            DataType::List(list) => self.normalize(&mut list.ty),
            DataType::Map(map) => {
                self.normalize(map.key_ty_mut());
                self.normalize(map.value_ty_mut());
            }
            DataType::Nullable(inner) => self.normalize(inner),
            DataType::Tuple(tuple) => tuple.elements.iter_mut().for_each(|ty| self.normalize(ty)),
            DataType::Intersection(types) => types.iter_mut().for_each(|ty| self.normalize(ty)),
            DataType::Struct(body) => self.fields(&mut body.fields),
            DataType::Enum(body) => body
                .variants
                .iter_mut()
                .for_each(|(_, variant)| self.fields(&mut variant.fields)),
            DataType::Reference(Reference::Named(reference)) => match &mut reference.inner {
                NamedReferenceType::Inline { dt, .. } => self.normalize(dt),
                NamedReferenceType::Reference { generics, .. } => {
                    generics.iter_mut().for_each(|(_, ty)| self.normalize(ty));
                }
                NamedReferenceType::Recursive(_) => {}
            },
            _ => {}
        }
    }

    fn fields(&self, fields: &mut Fields) {
        match fields {
            Fields::Named(fields) => fields.fields.iter_mut().for_each(|(_, field)| {
                if let Some(ty) = &mut field.ty {
                    self.normalize(ty);
                }
            }),
            Fields::Unnamed(fields) => fields.fields.iter_mut().for_each(|field| {
                if let Some(ty) = &mut field.ty {
                    self.normalize(ty);
                }
            }),
            Fields::Unit => {}
        }
    }
}
