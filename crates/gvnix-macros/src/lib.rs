//! `define_schema!` (04 §3). Re-exported by `gvnix-applet-api`; never depend on this crate
//! directly.
//!
//! ```text
//! define_schema! {
//!     pub LS = "coreutils.ls" @ 1 {
//!         name : Path [Free] "file name as given/listed",
//!         mode : Mode [Stat] "permission bits" ; platforms = UNIX,
//!     }
//! }
//! ```
//!
//! generates a unit struct `LS` that derefs to its `Arc<Schema>` (every field present) and
//! has one `FieldId` constant per field (`LS::NAME`, `LS::MODE`).

use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::ext::IdentExt as _;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Ident, LitStr, Token, Visibility, braced, bracketed};

struct Field {
    /// Dotted for nested fields (`owner.name`).
    name: String,
    span: proc_macro2::Span,
    ty: Ident,
    cost: Ident,
    doc: LitStr,
    platforms: Vec<Ident>,
}

impl Parse for Field {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        // A raw identifier names a field after a Rust keyword: `r#type` is the field
        // `type`, and its constant is `TYPE` (`unraw`; stat review, CONTRACT_REQUEST §7).
        let first: Ident = input.parse()?;
        let span = first.span();
        let mut name = first.unraw().to_string();
        while input.peek(Token![.]) {
            input.parse::<Token![.]>()?;
            let part: Ident = input.parse()?;
            name.push('.');
            name.push_str(&part.unraw().to_string());
        }
        input.parse::<Token![:]>()?;
        let ty: Ident = input.parse()?;
        let c;
        bracketed!(c in input);
        let cost: Ident = c.parse()?;
        let doc: LitStr = input.parse()?;
        if doc.value().trim().is_empty() {
            return Err(syn::Error::new(
                doc.span(),
                "every field needs a doc string",
            ));
        }
        let mut platforms = Vec::new();
        if input.peek(Token![;]) {
            input.parse::<Token![;]>()?;
            let kw: Ident = input.parse()?;
            if kw != "platforms" {
                return Err(syn::Error::new(kw.span(), "expected `platforms = …`"));
            }
            input.parse::<Token![=]>()?;
            platforms.push(input.parse()?);
            while input.peek(Token![|]) {
                input.parse::<Token![|]>()?;
                platforms.push(input.parse()?);
            }
        }
        Ok(Field {
            name,
            span,
            ty,
            cost,
            doc,
            platforms,
        })
    }
}

struct Def {
    vis: Visibility,
    ident: Ident,
    applet: LitStr,
    version: String,
    fields: Punctuated<Field, Token![,]>,
}

impl Parse for Def {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let vis: Visibility = input.parse()?;
        let ident: Ident = input.parse()?;
        input.parse::<Token![=]>()?;
        let applet: LitStr = input.parse()?;
        input.parse::<Token![@]>()?;
        let lit: syn::Lit = input.parse()?;
        let version = match &lit {
            syn::Lit::Int(i) => i.base10_digits().to_string(),
            syn::Lit::Float(f) => f.base10_digits().to_string(),
            syn::Lit::Str(s) => s.value(),
            _ => {
                return Err(syn::Error::new(
                    lit.span(),
                    "expected a version like 1 or \"1.2\"",
                ));
            }
        };
        let body;
        braced!(body in input);
        let fields = body.parse_terminated(Field::parse, Token![,])?;
        Ok(Def {
            vis,
            ident,
            applet,
            version,
            fields,
        })
    }
}

const TYPES: &[&str] = &[
    "Bool",
    "I64",
    "U64",
    "F64",
    "Str",
    "Bytes",
    "StrOrBytes",
    "Path",
    "Mode",
    "Time",
    "Dur",
    "List",
    "Map",
];
const COSTS: &[&str] = &["Free", "Stat", "Lookup", "Expensive"];

#[proc_macro]
pub fn define_schema(input: TokenStream) -> TokenStream {
    let def = syn::parse_macro_input!(input as Def);
    match expand(def) {
        Ok(t) => t.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn expand(def: Def) -> syn::Result<proc_macro2::TokenStream> {
    let Def {
        vis,
        ident,
        applet,
        version,
        fields,
    } = def;
    let api = quote!(::gvnix_applet_api::__private);
    let mut seen = std::collections::BTreeSet::new();
    let mut consts = Vec::new();
    let mut defs = Vec::new();
    for (i, f) in fields.iter().enumerate() {
        let name = f.name.clone();
        if !seen.insert(name.clone()) {
            return Err(syn::Error::new(f.span, "duplicate field"));
        }
        if !TYPES.contains(&f.ty.to_string().as_str()) {
            return Err(syn::Error::new(
                f.ty.span(),
                format!("unknown type; expected one of {}", TYPES.join(", ")),
            ));
        }
        if !COSTS.contains(&f.cost.to_string().as_str()) {
            return Err(syn::Error::new(
                f.cost.span(),
                format!("unknown cost; expected one of {}", COSTS.join(", ")),
            ));
        }
        let cname = format_ident!("{}", name.to_uppercase().replace('.', "_"));
        let idx = i as u32;
        let doc = &f.doc;
        consts.push(quote! {
            #[doc = #doc]
            pub const #cname: #api::FieldId = #idx;
        });
        let (ty, cost) = (&f.ty, &f.cost);
        let platforms = if f.platforms.is_empty() {
            quote!(#api::PlatformSet::ALL)
        } else {
            let ps = &f.platforms;
            quote!(#api::PlatformSet(0 #(| #api::PlatformSet::#ps.0)*))
        };
        defs.push(quote! {
            #api::FieldDef::new(#name, #api::LogicalType::#ty, #api::FieldCost::#cost, #doc)
                .platforms(#platforms)
        });
    }
    let doc = format!("Schema `{}@{version}` (`define_schema!`).", applet.value());
    Ok(quote! {
        #[doc = #doc]
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[derive(Debug)]
        #vis struct #ident;

        impl #ident {
            #(#consts)*

            /// The full schema with every field present.
            pub fn schema() -> #api::Arc<#api::Schema> {
                static S: ::std::sync::OnceLock<#api::Arc<#api::Schema>> = ::std::sync::OnceLock::new();
                S.get_or_init(|| {
                    #api::Arc::new(#api::Schema::producer(
                        #api::SchemaId::new(#applet, #version),
                        ::std::vec![#(#defs),*],
                    ))
                })
                .clone()
            }
        }

        impl ::std::ops::Deref for #ident {
            type Target = #api::Arc<#api::Schema>;
            fn deref(&self) -> &Self::Target {
                static S: ::std::sync::OnceLock<#api::Arc<#api::Schema>> = ::std::sync::OnceLock::new();
                S.get_or_init(#ident::schema)
            }
        }
    })
}
