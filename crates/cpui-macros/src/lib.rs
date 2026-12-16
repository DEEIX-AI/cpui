//! Proc macros re-exported by `cpui`.

use proc_macro::TokenStream;
use quote::quote;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{Expr, ItemFn, Meta, Token};

fn is_run_call(call: &syn::ExprCall) -> bool {
    let Expr::Path(path) = &*call.func else {
        return false;
    };
    let mut segments = path.path.segments.iter();
    let Some(last) = segments.next_back() else {
        return false;
    };
    if last.ident != "run" || call.args.len() != 2 {
        return false;
    }
    path.path.segments.len() == 1
        || path
            .path
            .segments
            .first()
            .is_some_and(|segment| segment.ident == "cpui" || segment.ident == "run")
}

/// Marks a function whose `cpui::run(options, app)` call becomes a hot-reloadable `cpui-dev`
/// module when the crate is compiled by `cpui-dev` as a generated shim.
///
/// Outside a `cpui-dev` shim this leaves the function unchanged, so normal `cargo run` builds
/// keep working.
///
/// `snapshot = serde` saves the app state with serde; `snapshot = custom` uses a
/// `cpui_view::Snapshot` implementation on the app type; omitting it starts fresh on reload.
#[proc_macro_attribute]
pub fn hmr(attr: TokenStream, item: TokenStream) -> TokenStream {
    let function = match syn::parse::<ItemFn>(item) {
        Ok(function) => function,
        Err(error) => return error.to_compile_error().into(),
    };
    let mode = match snapshot_mode(attr) {
        Ok(mode) => mode,
        Err(error) => return error.to_compile_error().into(),
    };
    let mut finder = RunCall {
        options: None,
        app: None,
    };
    finder.visit_item_fn(&function);
    let (Some(options), Some(app)) = (finder.options, finder.app) else {
        return syn::Error::new_spanned(
            &function.sig,
            "cpui::hmr needs a `cpui::run(options, app)` call in this function",
        )
        .to_compile_error()
        .into();
    };
    let snapshot = match mode {
        SnapshotMode::Serde => quote!(snapshot = serde,),
        SnapshotMode::Custom => quote!(snapshot = custom,),
        SnapshotMode::None => quote!(),
    };
    let mut prefix = Vec::new();
    for statement in &function.block.stmts {
        let mut probe = RunProbe(false);
        probe.visit_stmt(statement);
        if probe.0 {
            break;
        }
        prefix.push(statement);
    }
    let module = syn::Ident::new(
        &format!("__cpui_hmr_{}", function.sig.ident),
        function.sig.ident.span(),
    );
    let expanded = quote! {
        #[allow(dead_code)]
        #function
        #[allow(unexpected_cfgs)]
        #[allow(non_snake_case, unused_imports)]
        mod #module {
            use super::*;
            #[cfg(feature = "cpui-hmr-shim")]
            cpui_view::__cpui_hmr_exports_factory! {
                factory = {
                    #(#prefix)*
                    (#options, #app)
                },
                #snapshot
            }
        }
    };
    expanded.into()
}

enum SnapshotMode {
    None,
    Serde,
    Custom,
}

fn snapshot_mode(attr: TokenStream) -> syn::Result<SnapshotMode> {
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let metas = parser.parse(attr)?;
    let mut mode = SnapshotMode::None;
    for meta in metas {
        let Meta::NameValue(named) = meta else {
            return Err(syn::Error::new_spanned(meta, "expected `snapshot = serde`"));
        };
        if !named.path.is_ident("snapshot") {
            return Err(syn::Error::new_spanned(
                named.path,
                "unknown cpui::hmr option",
            ));
        }
        let name = match named.value {
            Expr::Path(path) if path.path.is_ident("serde") => SnapshotMode::Serde,
            Expr::Path(path) if path.path.is_ident("custom") => SnapshotMode::Custom,
            Expr::Path(path) if path.path.is_ident("none") => SnapshotMode::None,
            Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(text),
                ..
            }) => match text.value().as_str() {
                "serde" => SnapshotMode::Serde,
                "custom" => SnapshotMode::Custom,
                "none" => SnapshotMode::None,
                _ => {
                    return Err(syn::Error::new_spanned(
                        text,
                        "expected serde, custom or none",
                    ));
                }
            },
            other => {
                return Err(syn::Error::new_spanned(
                    other,
                    "expected serde, custom or none",
                ));
            }
        };
        mode = name;
    }
    Ok(mode)
}

struct RunProbe(bool);

impl<'ast> Visit<'ast> for RunProbe {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if self.0 {
            return;
        }
        if is_run_call(call) {
            self.0 = true;
            return;
        }
        visit::visit_expr_call(self, call);
    }
}

struct RunCall<'a> {
    options: Option<&'a Expr>,
    app: Option<&'a Expr>,
}

impl<'ast> Visit<'ast> for RunCall<'ast> {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if self.options.is_some() {
            return;
        }
        if is_run_call(call) {
            self.options = Some(&call.args[0]);
            self.app = Some(&call.args[1]);
            return;
        }
        visit::visit_expr_call(self, call);
    }
}
