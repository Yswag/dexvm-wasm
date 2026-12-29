//! Minimal java.lang.reflect: `Field` payloads from `Class.getDeclaredField`,
//! with `AccessibleObject.setAccessible` and `Field.set/get`. Host-owned
//! shim classes keep no instance fields, so field writes there are accepted
//! and exposed through the corresponding natives (e.g. the
//! `headers$delegate` install is reflected in `HttpSource.getHeaders()`
//! defaults); real dex classes get strict NoSuchFieldException semantics.

use crate::vm::native::*;

pub(crate) fn class_get_declared_field(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::ClassObj(ClassOrPrim::Class(cid))) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let cid = *cid;
    let name = jstr(vm, args[1])?;
    if vm.class_has_instance_fields(cid) && vm.class_field_offset(cid, &name).is_none() {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/NoSuchFieldException;",
            format!("{} on {}.", name, vm.class_desc_str(cid)),
        )));
    }
    let name_id = vm.intern(&name);
    alloc(
        vm,
        "Ljava/lang/reflect/Field;",
        Native::Field {
            class: cid,
            name: name_id,
        },
    )
}

/// `class_id` followed by every superclass and superinterface.
fn class_ancestry(vm: &Vm, class_id: u32) -> Vec<u32> {
    let mut out = vec![class_id];
    let mut next = 0;
    while next < out.len() {
        let class = &vm.classes[out[next] as usize];
        for parent in class.superclass.iter().chain(&class.interfaces) {
            if !out.contains(parent) {
                out.push(*parent);
            }
        }
        next += 1;
    }
    out
}

// wasm: `Class.getField` / `Class.getMethod`. keiyoushi core only probes which
// ext-lib members the app has, so a missing one must throw rather than resolve.
pub(crate) fn class_get_field(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::ClassObj(ClassOrPrim::Class(cid))) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let cid = *cid;
    let name = jstr(vm, args[1])?;
    let name_id = vm.intern(&name);
    let owner = class_ancestry(vm, cid).into_iter().find(|c| {
        let class = &vm.classes[*c as usize];
        class.static_fields.keys().any(|(n, _)| *n == name_id)
            || class.instance_fields.iter().any(|(n, _, _)| *n == name_id)
    });
    let Some(class) = owner else {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/NoSuchFieldException;",
            name,
        )));
    };
    alloc(
        vm,
        "Ljava/lang/reflect/Field;",
        Native::Field {
            class,
            name: name_id,
        },
    )
}

/// The returned `Method` is opaque: `invoke` is not supported.
pub(crate) fn class_get_method(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::ClassObj(ClassOrPrim::Class(cid))) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let cid = *cid;
    let name = jstr(vm, args[1])?;
    let params = class_params_sig(vm, args.get(2).copied())?;
    let name_id = vm.intern(&name);
    let found = class_ancestry(vm, cid).into_iter().any(|c| {
        vm.classes[c as usize]
            .methods
            .iter()
            .any(|m| m.name == name_id && vm.str_of(m.sig).starts_with(&params))
    });
    if !found {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/NoSuchMethodException;",
            format!("{}.{name}{params}", vm.class_desc_str(cid)),
        )));
    }
    alloc(vm, "Ljava/lang/reflect/Method;", Native::Opaque)
}

pub(crate) fn accessible_set_accessible(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

fn field_targets(vm: &Vm, field: JValue) -> Option<(u32, u32)> {
    match payload(vm, field) {
        Some(Native::Field { class, name }) => Some((*class, *name)),
        _ => None,
    }
}

pub(crate) fn field_set(vm: &mut Vm, args: &[JValue]) -> R {
    let Some((class, name)) = field_targets(vm, args[0]) else {
        return Err(npe(vm));
    };
    let name_str = vm.str_of(name).to_string();
    if !vm.class_has_instance_fields(class) {
        return Ok(JValue::Null);
    }
    let ok = vm.instance_field_set(args[1].as_obj(), &name_str, args[2]);
    if !ok {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/NoSuchFieldException;",
            format!("{} on {}.", name_str, vm.class_desc_str(class)),
        )));
    }
    Ok(JValue::Null)
}

pub(crate) fn field_get(vm: &mut Vm, args: &[JValue]) -> R {
    let Some((class, name)) = field_targets(vm, args[0]) else {
        return Err(npe(vm));
    };
    let name_str = vm.str_of(name).to_string();
    if !vm.class_has_instance_fields(class) {
        return Ok(JValue::Null);
    }
    match vm.instance_field(args[1].as_obj(), &name_str) {
        Some(v) => Ok(v),
        None => Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/NoSuchFieldException;",
            format!("{} on {}.", name_str, vm.class_desc_str(class)),
        ))),
    }
}

fn class_param_desc(vm: &mut Vm, v: JValue) -> Result<String, NatErr> {
    match payload(vm, v) {
        Some(Native::ClassObj(ClassOrPrim::Class(cid))) => {
            Ok(vm.str_of(vm.classes[*cid as usize].descriptor).to_string())
        }
        Some(Native::ClassObj(ClassOrPrim::Primitive(ch))) => Ok((*ch as char).to_string()),
        _ => Err(npe(vm)),
    }
}

/// `(params)` part of a signature from a `Class[]` argument.
fn class_params_sig(vm: &mut Vm, params: Option<JValue>) -> Result<String, NatErr> {
    let mut sig = String::from("(");
    if let Some(Native::Array(ArrayData::Obj(items))) = params.and_then(|arr| payload(vm, arr)) {
        let items = items.clone();
        for item in items {
            sig.push_str(&class_param_desc(vm, item)?);
        }
    }
    sig.push(')');
    Ok(sig)
}

// wasm: `Class.getConstructor(Class...)` / `Class.getDeclaredConstructor(Class...)`.
pub(crate) fn class_get_constructor(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::ClassObj(ClassOrPrim::Class(cid))) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let cid = *cid;
    let sig = class_params_sig(vm, args.get(1).copied())? + "V";

    let class_desc = vm.classes[cid as usize].descriptor;
    let mref = MethodRef {
        name: vm.intern("<init>"),
        sig: vm.intern(&sig),
        ret: 0,
        args: Vec::new(),
        class_desc,
    };
    if vm.resolve_target(InvokeKind::Direct, &mref, None, 0).is_err() {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/NoSuchMethodException;",
            format!("{}.<init>{sig}", vm.class_desc_str(cid)),
        )));
    }
    alloc(
        vm,
        "Ljava/lang/reflect/Constructor;",
        Native::Constructor { class: cid, sig },
    )
}

// wasm: `Constructor.newInstance(Object...)`.
pub(crate) fn constructor_new_instance(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Constructor { class, sig }) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let (cid, sig) = (*class, sig.clone());
    let obj = vm.alloc_instance(cid).map_err(nat_fatal)?;
    let mut call_args = vec![JValue::Obj(obj)];
    if let Some(arr) = args.get(1).copied() {
        if !arr.is_null_ref() {
            if let Some(Native::Array(ArrayData::Obj(items))) = payload(vm, arr) {
                call_args.extend(items.iter().copied());
            }
        }
    }
    let class_desc = vm.classes[cid as usize].descriptor;
    let mref = MethodRef {
        name: vm.intern("<init>"),
        sig: vm.intern(&sig),
        ret: 0,
        args: Vec::new(),
        class_desc,
    };
    let target = vm
        .resolve_target(InvokeKind::Direct, &mref, Some(obj), 0)
        .map_err(nat_fatal)?;
    vm.call_target(target, call_args).map_err(nat_fatal)?;
    Ok(JValue::Obj(obj))
}

/// `Class.getFields()`: public fields, inherited ones included.
fn class_get_fields(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::ClassObj(ClassOrPrim::Class(cid))) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    let mut fields: Vec<(u32, u32)> = Vec::new();
    for class in class_ancestry(vm, *cid) {
        let info = &vm.classes[class as usize];
        let mut statics: Vec<_> = info
            .static_fields
            .iter()
            .filter(|(_, (owner, _))| *owner == class)
            .map(|((name, _), (_, offset))| (*offset, *name))
            .collect();
        statics.sort_unstable();
        fields.extend(statics.into_iter().map(|(_, name)| (class, name)));
        let public = info.instance_fields.iter().filter(|(_, _, flags)| flags & 1 != 0);
        fields.extend(public.map(|(name, _, _)| (class, *name)));
    }
    let mut seen = std::collections::HashSet::new();
    fields.retain(|(_, name)| seen.insert(*name));
    let mut objects = Vec::with_capacity(fields.len());
    for (class, name) in fields {
        let field = Native::Field { class, name };
        objects.push(alloc(vm, "Ljava/lang/reflect/Field;", field)?);
    }
    alloc_arr(vm, "Ljava/lang/reflect/Field;", objects.len(), move || {
        ArrayData::Obj(objects)
    })
}

fn field_get_name(vm: &mut Vm, args: &[JValue]) -> R {
    let (_, name) = field_targets(vm, args[0]).ok_or_else(|| npe(vm))?;
    let name = vm.str_of(name).to_string();
    Ok(new_str(vm, &name))
}

fn field_get_boolean(vm: &mut Vm, args: &[JValue]) -> R {
    let value = field_get(vm, args)?;
    Ok(JValue::Int(i32::from(bool_of(vm, value))))
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/lang/Class;", "getFields", "()[Ljava/lang/reflect/Field;", true, class_get_fields),
    ne!("Ljava/lang/reflect/Field;", "getName", "()Ljava/lang/String;", true, field_get_name),
    ne!("Ljava/lang/reflect/Field;", "getBoolean", "(Ljava/lang/Object;)Z", true, field_get_boolean),
    ne!(
        "Ljava/lang/Class;",
        "getDeclaredField",
        "(Ljava/lang/String;)Ljava/lang/reflect/Field;",
        true,
        class_get_declared_field
    ),
    ne!(
        "Ljava/lang/Class;",
        "getField",
        "(Ljava/lang/String;)Ljava/lang/reflect/Field;",
        true,
        class_get_field
    ),
    ne!(
        "Ljava/lang/Class;",
        "getMethod",
        "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;",
        true,
        class_get_method
    ),
    ne!(
        "Ljava/lang/Class;",
        "getConstructor",
        "([Ljava/lang/Class;)Ljava/lang/reflect/Constructor;",
        true,
        class_get_constructor
    ),
    ne!(
        "Ljava/lang/Class;",
        "getDeclaredConstructor",
        "([Ljava/lang/Class;)Ljava/lang/reflect/Constructor;",
        true,
        class_get_constructor
    ),
    ne!(
        "Ljava/lang/reflect/Constructor;",
        "newInstance",
        "([Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        constructor_new_instance
    ),
    ne!(
        "Ljava/lang/reflect/AccessibleObject;",
        "setAccessible",
        "(Z)V",
        true,
        accessible_set_accessible
    ),
    ne!(
        "Ljava/lang/reflect/AccessibleObject;",
        "setAccessible",
        "(Z)Z",
        true,
        accessible_set_accessible
    ),
    ne!(
        "Ljava/lang/reflect/Field;",
        "set",
        "(Ljava/lang/Object;Ljava/lang/Object;)V",
        true,
        field_set
    ),
    ne!(
        "Ljava/lang/reflect/Field;",
        "get",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        field_get
    ),
];
