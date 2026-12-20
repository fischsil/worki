use proc_macro::TokenStream;
use proc_macro2::Span;
use quote::{format_ident, quote};
use syn::parse::ParseStream;
use syn::punctuated::Punctuated;
use syn::{parse_macro_input, FnArg, Ident, ItemFn, MetaList, Pat, Path, ReturnType, Token, Type};

/// Adds `__ws_<name>`, which runs the function for a WebSocket call: `State`, `AppHandle` and
/// `Stream` parameters come from the app and the connection, the rest from the camelCase args.
/// Sync functions go to `crate::rpc::run_sync`, in the order their calls arrived.
///
/// `#[command(changes(Projects, Sessions))]` names the `crate::rpc::Data` the command changes:
/// every client is told to load it again once the command ended, also when it failed halfway.
#[proc_macro_attribute]
pub fn command(attr: TokenStream, item: TokenStream) -> TokenStream {
    let changes = parse_macro_input!(attr with changed_data);
    let function = parse_macro_input!(item as ItemFn);
    match expand(&function, &changes) {
        Ok(call) => quote!(#function #call).into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn changed_data(input: ParseStream) -> syn::Result<Vec<Ident>> {
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let list: MetaList = input.parse()?;
    if !list.path.is_ident("changes") {
        return Err(syn::Error::new_spanned(list.path, "expected `changes(…)`"));
    }
    let data = list.parse_args_with(Punctuated::<Ident, Token![,]>::parse_terminated)?;
    Ok(data.into_iter().collect())
}

fn expand(function: &ItemFn, changes: &[Ident]) -> syn::Result<proc_macro2::TokenStream> {
    let sig = &function.sig;
    let name = &sig.ident;
    let vis = &function.vis;
    let call = format_ident!("__ws_{name}");
    let command = name.to_string();

    let mut params = Vec::new();
    let mut values = Vec::new();
    for (i, input) in sig.inputs.iter().enumerate() {
        let FnArg::Typed(typed) = input else {
            return Err(syn::Error::new_spanned(input, "commands take no self"));
        };
        let Pat::Ident(pat) = &*typed.pat else {
            return Err(syn::Error::new_spanned(
                &typed.pat,
                "expected a plain parameter name",
            ));
        };
        let param = &pat.ident;
        let ty = &typed.ty;
        let key = camel_case(&param.to_string());
        let value = match last_segment(ty).as_deref() {
            Some("State") => quote!(__app.state()),
            Some("AppHandle" | "App") => quote!(__app.clone()),
            Some("Stream") => {
                quote!(crate::rpc::Stream::from_arg(&__conn, __args.get_mut(#key).map(::serde_json::Value::take))?)
            }
            _ => quote!(::serde_json::from_value(
                __args.get_mut(#key).map(::serde_json::Value::take).unwrap_or_default()
            ).map_err(|e| format!("invalid args `{}` for command `{}`: {e}", #key, #command))?),
        };
        let local = format_ident!("__arg{i}");
        params.push(quote!(let #local: #ty = #value;));
        values.push(local);
    }

    let run = quote!(#name(#(#values),*));
    let run = if sig.asyncness.is_some() {
        quote!(#run.await)
    } else {
        run
    };
    let reply = match &sig.output {
        ReturnType::Default => quote!({ #run; Ok(::serde_json::Value::Null) }),
        ReturnType::Type(_, ty)
            if matches!(last_segment(ty).as_deref(), Some("CmdResult" | "Result")) =>
        {
            quote!(#run.and_then(|out| ::serde_json::to_value(out).map_err(|e| e.to_string())))
        }
        ReturnType::Type(..) => quote!(::serde_json::to_value(#run).map_err(|e| e.to_string())),
    };
    let body = quote!({
        #[allow(unused_mut, unused_variables)]
        let mut __args = __args;
        #(#params)*
        #reply
    });

    let wrapped = if sig.asyncness.is_some() {
        quote!(Box::pin(async move { let __app = &__app; #body }))
    } else {
        quote!(crate::rpc::run_sync(&__app, move |__app| #body))
    };
    let wrapped = if changes.is_empty() {
        wrapped
    } else {
        quote!(crate::rpc::then_changed(__app.clone(), #wrapped, &[#(crate::rpc::Data::#changes),*]))
    };
    Ok(quote! {
        #[doc(hidden)]
        #[allow(unused_variables)]
        #vis fn #call(
            __app: crate::rpc::Ctx,
            __conn: crate::rpc::Conn,
            __args: ::serde_json::Value,
        ) -> crate::rpc::Reply {
            #[allow(unused_imports)]
            use crate::rpc::prelude::*;
            #wrapped
        }
    })
}

/// `commands![a::b, c]`: `dispatch`, which runs a call by command name, and `COMMANDS`.
#[proc_macro]
pub fn commands(input: TokenStream) -> TokenStream {
    let paths = parse_macro_input!(input with Punctuated::<Path, Token![,]>::parse_terminated);
    let mut names = Vec::new();
    let mut calls = Vec::new();
    for path in &paths {
        let mut call = path.clone();
        let last = call.segments.last_mut().expect("a command path");
        names.push(last.ident.to_string());
        last.ident = Ident::new(&format!("__ws_{}", last.ident), Span::call_site());
        calls.push(call);
    }
    quote! {
        pub const COMMANDS: &[&str] = &[#(#names),*];

        pub fn dispatch(
            app: crate::rpc::Ctx,
            conn: crate::rpc::Conn,
            cmd: &str,
            args: ::serde_json::Value,
        ) -> crate::rpc::Reply {
            match cmd {
                #(#names => #calls(app, conn, args),)*
                _ => {
                    let error = format!("command {cmd} not found");
                    Box::pin(async move { Err(error) })
                }
            }
        }
    }
    .into()
}

fn last_segment(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => path.path.segments.last().map(|s| s.ident.to_string()),
        _ => None,
    }
}

fn camel_case(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in name.trim_start_matches('_').chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}
