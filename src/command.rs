//! Infer a command's frontend types from its Rust signature.
//!
//! Specta no longer collects function signatures, and Tauri 3 does not yet expose
//! command metadata, so [`command`](crate::command) passes the names it parsed and the
//! function itself; the traits here read the argument and result types off the function.

use specta::{Type, Types, datatype::DataType};
use tauri::{
    Runtime,
    ipc::{CommandScope, GlobalScope, ScopeObject},
};

/// A command as seen by the exporter.
#[doc(hidden)]
#[derive(Clone)]
pub struct Command {
    /// The name Tauri's invoke handler accepts.
    pub(crate) name: String,
    /// Whether argument keys are snake_case on the wire, instead of Tauri's camelCase.
    pub(crate) snake_case: bool,
    pub(crate) docs: String,
    /// The arguments the frontend sends, in declaration order.
    pub(crate) arguments: Vec<(&'static str, DataType)>,
    /// `None` for a unit return.
    pub(crate) result: Option<DataType>,
}

/// A function accepted by `#[tauri::command]`, with at most sixteen arguments.
///
/// The marker keeps the implementations for each argument count, and for synchronous and
/// asynchronous results, from overlapping.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "this function cannot be exported as a Tauri command",
    label = "not a supported command signature",
    note = "commands are free functions with at most sixteen arguments"
)]
pub trait CommandSignature<Marker> {
    type Arguments;
    type ArgumentMarkers;
    type Result;
    type ResultMarker;

    /// `names` holds every argument of the function in declaration order, injected ones included.
    fn into_command(
        self,
        name: &str,
        snake_case: bool,
        docs: &str,
        names: &'static [&'static str],
        types: &mut Types,
    ) -> Command
    where
        Self::Arguments: CommandArguments<Self::ArgumentMarkers>,
        Self::Result: CommandResult<Self::ResultMarker>;
}

/// All arguments of a command, as a tuple.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "a command argument cannot be exported",
    note = "derive or implement `specta::Type` for every argument the frontend sends",
    note = "`State`, `AppHandle`, `Window`, `Webview`, `WebviewWindow`, `CommandScope` and `GlobalScope` are injected by Tauri"
)]
pub trait CommandArguments<Markers> {
    fn collect(names: &'static [&'static str], types: &mut Types) -> Vec<(&'static str, DataType)>;
}

#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be exported as a command argument",
    label = "this argument is missing `specta::Type`",
    note = "derive or implement `specta::Type` for `{Self}`"
)]
pub trait CommandArgument<Marker> {
    /// `None` when Tauri injects the argument instead of reading it from the payload.
    fn datatype(types: &mut Types) -> Option<DataType>;
}

#[doc(hidden)]
pub enum Sent {}

impl<T: Type> CommandArgument<Sent> for T {
    fn datatype(types: &mut Types) -> Option<DataType> {
        Some(T::definition(types))
    }
}

#[doc(hidden)]
pub enum Injected {}

macro_rules! injected {
    ($(<$generic:ident: $bound:path> $argument:ty),+ $(,)?) => {$(
        impl<$generic: $bound> CommandArgument<Injected> for $argument {
            fn datatype(_: &mut Types) -> Option<DataType> {
                None
            }
        }
    )+};
}

impl<T: Send + Sync + 'static> CommandArgument<Injected> for tauri::State<'_, T> {
    fn datatype(_: &mut Types) -> Option<DataType> {
        None
    }
}

injected!(
    <R: Runtime> tauri::AppHandle<R>,
    <R: Runtime> tauri::Window<R>,
    <R: Runtime> tauri::Webview<R>,
    <R: Runtime> tauri::WebviewWindow<R>,
    <T: ScopeObject> CommandScope<T>,
    <T: ScopeObject> GlobalScope<T>,
);

/// The declared return type of a command.
// The notes avoid `{Self}`: for an `async fn` it is the opaque future, not the type to fix.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "this command's result cannot be exported",
    label = "needs a `specta::Type` implementation",
    note = "derive or implement `specta::Type` for the returned type",
    note = "for an `async fn`, the type to fix is the one after `Output =`"
)]
pub trait CommandResult<Marker> {
    /// `None` for a unit return.
    fn datatype(types: &mut Types) -> Option<DataType>;
}

#[doc(hidden)]
pub enum Returned {}

impl<T: Type> CommandResult<Returned> for T {
    fn datatype(types: &mut Types) -> Option<DataType> {
        unit_as_none(T::definition(types))
    }
}

#[doc(hidden)]
pub enum Awaited {}

impl<F> CommandResult<Awaited> for F
where
    F: Future,
    F::Output: Type,
{
    fn datatype(types: &mut Types) -> Option<DataType> {
        unit_as_none(F::Output::definition(types))
    }
}

fn unit_as_none(datatype: DataType) -> Option<DataType> {
    match &datatype {
        DataType::Tuple(tuple) if tuple.elements.is_empty() => None,
        _ => Some(datatype),
    }
}

macro_rules! signature {
    ($($argument:ident: $marker:ident),*) => {
        impl<$($argument, $marker),*> CommandArguments<($($marker,)*)> for ($($argument,)*)
        where
            $($argument: CommandArgument<$marker>,)*
        {
            #[allow(unused_mut, unused_variables)]
            fn collect(names: &'static [&'static str], types: &mut Types) -> Vec<(&'static str, DataType)> {
                let mut names = names.iter().copied();
                let mut arguments = Vec::new();
                $(
                    let name = names.next().expect("the command macro names every argument");
                    if let Some(datatype) = $argument::datatype(types) {
                        arguments.push((name, datatype));
                    }
                )*
                arguments
            }
        }

        impl<F, Output, OutputMarker, $($argument, $marker),*>
            CommandSignature<($($argument, $marker,)* Output, OutputMarker)> for F
        where
            for<'a> &'a F: Fn($($argument),*) -> Output,
        {
            type Arguments = ($($argument,)*);
            type ArgumentMarkers = ($($marker,)*);
            type Result = Output;
            type ResultMarker = OutputMarker;

            fn into_command(
                self,
                name: &str,
                snake_case: bool,
                docs: &str,
                names: &'static [&'static str],
                types: &mut Types,
            ) -> Command
            where
                Self::Arguments: CommandArguments<Self::ArgumentMarkers>,
                Self::Result: CommandResult<Self::ResultMarker>,
            {
                Command {
                    name: name.to_owned(),
                    snake_case,
                    docs: docs.to_owned(),
                    arguments: Self::Arguments::collect(names, types),
                    result: Self::Result::datatype(types),
                }
            }
        }
    };
}

signature!();
signature!(A1: M1);
signature!(A1: M1, A2: M2);
signature!(A1: M1, A2: M2, A3: M3);
signature!(A1: M1, A2: M2, A3: M3, A4: M4);
signature!(A1: M1, A2: M2, A3: M3, A4: M4, A5: M5);
signature!(A1: M1, A2: M2, A3: M3, A4: M4, A5: M5, A6: M6);
signature!(A1: M1, A2: M2, A3: M3, A4: M4, A5: M5, A6: M6, A7: M7);
signature!(A1: M1, A2: M2, A3: M3, A4: M4, A5: M5, A6: M6, A7: M7, A8: M8);
signature!(A1: M1, A2: M2, A3: M3, A4: M4, A5: M5, A6: M6, A7: M7, A8: M8, A9: M9);
signature!(A1: M1, A2: M2, A3: M3, A4: M4, A5: M5, A6: M6, A7: M7, A8: M8, A9: M9, A10: M10);
signature!(A1: M1, A2: M2, A3: M3, A4: M4, A5: M5, A6: M6, A7: M7, A8: M8, A9: M9, A10: M10, A11: M11);
signature!(A1: M1, A2: M2, A3: M3, A4: M4, A5: M5, A6: M6, A7: M7, A8: M8, A9: M9, A10: M10, A11: M11, A12: M12);
signature!(A1: M1, A2: M2, A3: M3, A4: M4, A5: M5, A6: M6, A7: M7, A8: M8, A9: M9, A10: M10, A11: M11, A12: M12, A13: M13);
signature!(A1: M1, A2: M2, A3: M3, A4: M4, A5: M5, A6: M6, A7: M7, A8: M8, A9: M9, A10: M10, A11: M11, A12: M12, A13: M13, A14: M14);
signature!(A1: M1, A2: M2, A3: M3, A4: M4, A5: M5, A6: M6, A7: M7, A8: M8, A9: M9, A10: M10, A11: M11, A12: M12, A13: M13, A14: M14, A15: M15);
signature!(A1: M1, A2: M2, A3: M3, A4: M4, A5: M5, A6: M6, A7: M7, A8: M8, A9: M9, A10: M10, A11: M11, A12: M12, A13: M13, A14: M14, A15: M15, A16: M16);
