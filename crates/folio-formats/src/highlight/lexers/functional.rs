//! Functional languages: Clojure, Common Lisp, Elixir, Erlang and Scheme.
use super::TokenKind::{
    Attribute, BaseN, BuiltIn, Character, Comment, ControlFlow, Documentation, Error, Extension,
    Float, Function, Import, Keyword, Normal, Number, Operator, Preprocessor, SpecialChar,
    SpecialString, String, Type, Variable, VerbatimString,
};
use super::table::{Go, Grammar, block_comment, context, include, line_comment, rule, words};

pub(super) static ELIXIR: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("#", Comment).enter("line comment"),
            rule("(@(?:moduledoc|doc|typedoc)\\s+(?:~[sS])?\"\"\")", Normal).enter("documentation"),
            rule("(@(?:moduledoc|doc|typedoc)\\s+\")", Normal).enter("short documentation"),
            rule("(\"[^\"]*\":)(?:\\s|$)", Variable),
            rule(r"(\b[\pL_]\w*[?!]?:)(?:\s|$)", Variable),
            words(
                Keyword,
                "def defp defmacro defmacrop defguard defguardp defdelegate",
            )
            .enter("defined name"),
            words(
                Keyword,
                "after and case defexception defimpl defmodule defoverridable defprotocol \
                 defrecord defstruct do end fn for in not or quote receive super unquote \
                 unquote_splicing when with",
            ),
            words(Import, "alias import require use"),
            words(
                ControlFlow,
                "catch cond else if raise reraise rescue throw try unless",
            ),
            words(Variable, "false nil true"),
            words(
                BuiltIn,
                "__CALLER__ __DIR__ __ENV__ __MODULE__ __STACKTRACE__",
            ),
            rule("\"\"\"", String).enter("text"),
            rule("'''", String).enter("single text"),
            rule("\"", String).enter("string"),
            rule("'", VerbatimString).enter("character list"),
            rule("~[a-zA-Z]\"\"\"", String).enter("text"),
            rule(r"~[a-z]\(", String).enter("sigil in parentheses"),
            rule(r"~[a-z]\[", String).enter("sigil in brackets"),
            rule(r"~[a-z]\{", String).enter("sigil in braces"),
            rule("~[a-z]<", String).enter("sigil in angles"),
            rule("~[a-z]/", String).enter("sigil in slashes"),
            rule(r"~[a-z]\|", String).enter("sigil in bars"),
            rule("~[a-z]\"", String).enter("sigil in quotes"),
            rule("~[a-z]'", String).enter("sigil in single quotes"),
            rule(
                r#"~[A-Z]+(?:\([^)]*\)|\[[^\]]*\]|\{[^}]*\}|<[^>]*>|/[^/]*/|\|[^|]*\||"[^"]*"|'[^']*')[a-zA-Z]*"#,
                String,
            ),
            rule("::", Operator),
            rule("=>", Operator),
            rule(":\"[^\"]*\"", Variable),
            rule(r":(?:[\pL_][\w@]*[?!]?)?", Variable),
            rule(r"\b0x[0-9a-fA-F]+|\b0b[01]+|\b0o[0-7]+", BaseN),
            rule(r"\b\d[\d_]*\.\d[\d_]*(?:[eE][-+]?\d+)?", Float),
            rule(r"\b\d[\d_]*(?:\.\.\d+)?", Number),
            rule(r"\?\\?\S", Character),
            rule(r"\b([\pL]\w*[?!]?)\(", Function),
            rule(r"\b_\w*", Comment),
            rule(r"\b\pL\w*[?!]?", Normal),
            rule("<<", Normal),
            rule(">>", Normal),
            rule(r"=~|\\\\|[-!&*+/<=>^|]", Error),
        ],
    ),
    context(
        "defined name",
        Normal,
        &[
            rule(r"\s+", Normal),
            rule(r"[\pL_]\w*[?!]?", Function).leave(),
        ],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context(
        "documentation",
        Documentation,
        &[
            rule("\"\"\"", Documentation).leave(),
            rule("`", Documentation).enter("code in documentation"),
        ],
    ),
    context(
        "code in documentation",
        Normal,
        &[rule("`", Normal).leave()],
    )
    .line_end(Go::Leave(1)),
    context(
        "short documentation",
        Documentation,
        &[
            rule(r#"\\."#, SpecialChar),
            rule(r"#\{", Function).enter("substitution"),
            rule("\"", Documentation).leave(),
        ],
    ),
    context("text", String, &[rule("\"\"\"", String).leave()]),
    context("single text", String, &[rule("'''", String).leave()]),
    context(
        "string",
        String,
        &[include("in strings"), rule("\"", String).leave()],
    ),
    context(
        "character list",
        VerbatimString,
        &[include("in strings"), rule("'", VerbatimString).leave()],
    ),
    context(
        "in strings",
        String,
        &[
            rule(r"\\.", SpecialChar),
            rule(r"#\{", Function).enter("substitution"),
        ],
    ),
    context(
        "substitution",
        Normal,
        &[rule(r"\}", Function).leave(), include("code")],
    ),
    context(
        "sigil in parentheses",
        String,
        &[include("in strings"), rule(r"\)[a-zA-Z]*", String).leave()],
    ),
    context(
        "sigil in brackets",
        String,
        &[include("in strings"), rule(r"\][a-zA-Z]*", String).leave()],
    ),
    context(
        "sigil in braces",
        String,
        &[include("in strings"), rule(r"\}[a-zA-Z]*", String).leave()],
    ),
    context(
        "sigil in angles",
        String,
        &[include("in strings"), rule(">[a-zA-Z]*", String).leave()],
    ),
    context(
        "sigil in slashes",
        String,
        &[include("in strings"), rule("/[a-zA-Z]*", String).leave()],
    ),
    context(
        "sigil in bars",
        String,
        &[include("in strings"), rule(r"\|[a-zA-Z]*", String).leave()],
    ),
    context(
        "sigil in quotes",
        String,
        &[include("in strings"), rule("\"[a-zA-Z]*", String).leave()],
    ),
    context(
        "sigil in single quotes",
        String,
        &[include("in strings"), rule("'[a-zA-Z]*", String).leave()],
    ),
    line_comment("line comment"),
]);

pub(super) static ERLANG: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule(
                "^-(?:module|export|include|define|undef|ifdef|ifndef|else|endif)",
                Keyword,
            ),
            rule("%", Comment).enter("line comment"),
            words(
                Keyword,
                "after begin case catch cond end fun if let of query receive",
            ),
            words(
                Operator,
                "and band bnot bor bsl bsr bxor div not or rem xor",
            ),
            rule("\"[^\"]*\"?", String),
            rule("'[^']*'?", Character),
            rule(r"\$\S", Number),
            rule(r"\b\d+#[0-9a-zA-Z]+", BaseN),
            rule(r"\b\d+\.\d+(?:[eE][-+]?\d+)?", Float),
            rule(r"\b[a-z][\w@]*(?::[a-z][\w@]*)?\(", Function),
            rule(r"\b[a-z][\w@]*:[a-z][\w@]*", Function),
            words(
                Function,
                "abs apply atom_to_list binary_to_list binary_to_term check_process_code \
                 concat_binary date delete_module disconnect_node element erase exit float \
                 float_to_list garbage_collect get get_keys group_leader halt hd integer_to_list \
                 is_alive is_atom is_binary is_boolean is_float is_function is_integer is_list \
                 is_number is_pid is_port is_process_alive is_record is_reference is_tuple length \
                 link list_to_atom list_to_binary list_to_float list_to_integer list_to_pid \
                 list_to_tuple load_module loaded localtime make_ref module_loaded node nodes now \
                 open_port pid_to_list port_close port_command port_connect port_control \
                 pre_loaded process_flag process_info processes purge_module put register \
                 registered round self setelement size spawn spawn_link spawn_opt split_binary \
                 statistics term_to_binary throw time tl trunc tuple_to_list unlink unregister \
                 whereis",
            ),
            rule(r"\b[a-z][\w@]*", Character),
            rule(r"\b[\p{Lu}_]\w*", Variable),
            rule(r"\d+", Number),
            rule(
                r"=:=|=/=|==|/=|=<|>=|->|<-|=>|\+\+|--|<<|>>|[-+*/<>=!]",
                Operator,
            ),
            rule(r"[()\[\]{},;.|:#?]", Function),
        ],
    ),
    line_comment("line comment"),
])
.separators("!%&()*+,-./:;<=>?[\\]^{|}~#");

pub(super) static CLOJURE: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule(";", Comment).enter("line comment"),
            rule("#_", Comment),
            rule(r"#\?@?", Preprocessor),
            rule("#\"", SpecialString).enter("pattern"),
            rule(r#"#'[^\s()\[\]{}";]+"#, Variable),
            rule("\"", String).enter("string"),
            rule(r"\\(?:\w+|.)", Character),
            rule(r"::?[\w][\w/.#-]*", Attribute),
            rule(r#"['`][^\s()\[\]{}";#'`~@]+"#, Attribute),
            rule(r#"(?:~@?|@)[^\s()\[\]{}";#'`~@]+"#, Attribute),
            words(
                BuiltIn,
                "def definline defmethod defmulti defonce defprotocol defrecord defstruct \
                 deftest deftype",
            )
            .enter("defined name"),
            words(BuiltIn, "defmacro defn defn-").enter("documented name"),
            words(
                Variable,
                "*1 *2 *3 *agent* *clojure-version* *command-line-args* *compile-files* *err* \
                 *file* *flush-on-newline* *in* *ns* *out* *print-dup* *print-length* \
                 *print-level* *print-meta* *print-readably* *warn-on-reflection* false nil true",
            ),
            words(Keyword, include_str!("words/clojure.txt")),
            rule(r"%\d*", Variable),
            rule(r"[-+]\d[\w.]*", Normal),
            rule(r"\b0[xX][0-9a-fA-F]+|\b\d+r[0-9a-zA-Z]+", BaseN),
            rule(r"\b\d+/\d+", Float),
            rule(r"\b\d+\.\d*(?:[eE][-+]?\d+)?M?", Float),
            rule(r"\B\.\d+(?:[eE][-+]?\d+)?M?", Float),
            rule(r"\b\d+N?", Number),
            rule(r"[\pL_*!?<>=$&|+-][\w*!?<>=$&|+'/#-]*", Normal),
        ],
    ),
    context(
        "defined name",
        Function,
        &[
            rule(r#"\s+[\w*!?<>=$&|+'/.-][\w*!?<>=$&|+'/.:#-]*\s*"#, Function).leave(),
            rule(r"\s+", Function).leave(),
        ],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context(
        "documented name",
        Function,
        &[rule(
            r#"\s+(?:[\w*!?<>=$&|+'/.-][\w*!?<>=$&|+'/.:#-]*\s*)?"#,
            Function,
        )
        .swap("documentation or code")],
    )
    .otherwise(Go::Leave(1)),
    context(
        "documentation or code",
        Normal,
        &[rule("\"", Documentation).swap("documentation")],
    )
    .otherwise(Go::Leave(1)),
    context(
        "documentation",
        Documentation,
        &[
            rule(r#"\\[abefnrtv"'?\\]"#, Character),
            rule("\"", Documentation).leave(),
        ],
    ),
    context(
        "string",
        String,
        &[
            rule(r#"\\[abefnrtv"'?\\]"#, SpecialChar),
            rule("\"", String).leave(),
        ],
    ),
    context(
        "pattern",
        SpecialString,
        &[
            rule(r#"\\["\\]"#, SpecialChar),
            rule("\"", SpecialString).leave(),
        ],
    ),
    line_comment("line comment"),
])
.separators("()[]{}.,;\"'`~@^");

pub(super) static SCHEME: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule("#;|;", Comment).enter("line comment"),
            rule(r"#\|", Comment).enter("comment"),
            rule(r"#!\w*", Extension),
            rule(r"#\\x[0-9a-fA-F]+", Character),
            rule(r"(#\\)\w\w", Character).enter("character name"),
            rule(r"#\\.", Character),
            rule("#[tf]", Number),
            rule("#[bdeiox]", SpecialChar).enter("number"),
            words(
                Extension,
                "define define* define-class define-generic define-macro define-method \
                 define-module define-private define-public define-syntax defined? defmacro",
            )
            .enter("defined name"),
            words(Operator, "* + - ... / < <= = => > >= _ ."),
            words(Keyword, include_str!("words/scheme.txt")),
            rule("\"", String).enter("string"),
            rule(r"([-+])\d+\.\d", Normal).enter("signed float"),
            rule(r"[-+/]\d+", Normal),
            include("numbers"),
            rule(r"[\[\]]", Operator),
            rule(r#"[^\s()\[\]{}";'`,#\d][^\s()\[\]{}";'`,]*"#, Normal),
        ],
    ),
    context(
        "numbers",
        Normal,
        &[
            rule(r"\b\d+(?:\.\d+(?:[eE][-+]?\d+)?|[eE][-+]?\d+)", Float),
            rule(r"\.\d+(?:[eE][-+]?\d+)?", Float),
            rule(r"\b\d+", Number),
        ],
    ),
    context(
        "signed float",
        Normal,
        &[rule(r"\d+\.\d+(?:[eE][-+]?\d+)?", Float).leave()],
    ),
    context(
        "number",
        Normal,
        &[
            rule(r"\d+(?:\.\d+(?:[eE][-+]?\d+)?|[eE][-+]?\d+)", Float).leave(),
            rule(r"[0-9a-fA-F]+", Number).leave(),
        ],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context("character name", Error, &[rule(r"\w+", Error).leave()]),
    context(
        "defined name",
        Normal,
        &[
            rule(r#"\s*[^\s()\[\]{}";'`,]+\s*"#, Function).leave(),
            rule(r"\s+", Function),
            rule(r"\(", Normal),
        ],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context(
        "string",
        String,
        &[rule(r"\\.", Character), rule("\"", String).leave()],
    ),
    line_comment("line comment"),
    block_comment(
        "comment",
        &[
            rule(r"\|#", Comment).leave(),
            rule(r"#\|", Comment).enter("comment"),
        ],
    ),
])
.separators("()[]{}\";'`,");

pub(super) static COMMON_LISP: Grammar = Grammar::new(&[
    context(
        "code",
        Normal,
        &[
            rule(";", Comment).enter("line comment"),
            rule(r"#\|", Comment).enter("comment"),
            rule(r"#\\.", Character),
            rule("#[box]", Character).enter("after a radix"),
            rule("#'", Operator).enter("function name"),
            rule(r"'[\w*+<>=/!?-]+", Type),
            words(
                Keyword,
                "defclass defconstant defgeneric define-compiler-macro define-condition \
                 define-method-combination define-modify-macro define-setf-expander \
                 define-symbol-macro defmacro defmethod defpackage defparameter defsetf defstruct \
                 defun defvar",
            )
            .enter("defined name"),
            words(
                Operator,
                "&allow-other-keys &aux &body &environment &key &optional &rest &whole * ** *** \
                 + ++ +++ - / // /// /= 1+ 1- < <= = > >=",
            ),
            words(
                Variable,
                "*break-on-signals* *compile-file-pathname* *compile-file-truename* \
                 *compile-print* *compile-verbose* *debug-io* *debugger-hook* \
                 *default-pathname-defaults* *error-output* *features* *gensym-counter* \
                 *load-pathname* *load-print* *load-truename* *load-verbose* *macroexpand-hook* \
                 *modules* *package* *print-array* *print-base* *print-case* *print-circle* \
                 *print-escape* *print-gensym* *print-length* *print-level* *print-lines* \
                 *print-miser-width* *print-pprint-dispatch* *print-pretty* *print-radix* \
                 *print-readably* *print-right-margin* *query-io* *random-state* *read-base* \
                 *read-default-float-format* *read-eval* *read-suppress* *readtable* \
                 *standard-input* *standard-output* *terminal-io* *trace-output*",
            ),
            words(
                BuiltIn,
                ":abort :adjustable :append :array :base :case :circle :conc-name :constructor \
                 :copier :count :create :default :device :direction :directory \
                 :displaced-index-offset :displaced-to :element-type :end :end1 :end2 :error \
                 :escape :external :from-end :gensym :host :index :inherited :initial-contents \
                 :initial-element :initial-offset :initial-value :input :io :junk-allowed :key \
                 :length :level :name :named :new-version :nicknames :output :output-file \
                 :overwrite :predicate :probe :radix :read-only :rehash-size :rehash-threshold \
                 :rename :rename-and-delete :start :start1 :start2 :stream :supersede :test \
                 :test-not :type :use :verbose :version",
            ),
            words(Keyword, include_str!("words/commonlisp.txt")),
            rule("\"", String).enter("string"),
            rule(r##"#[^\s()'\\"]+"##, Normal),
            rule(r"(-)(?:[\s\d)]|$)", Operator),
            rule(r"\b\d+\.\d*(?:[eE][-+]?\d+)?", Float),
            rule(r"\.\d+(?:[eE][-+]?\d+)?", Float),
            rule(r"\b\d+", Number),
            rule(r#"[^\s()";'`,#\d][^\s()";'`,]*"#, Normal),
        ],
    ),
    context(
        "function name",
        Normal,
        &[rule(r"[\w*+<>=/!?-]+", Normal).leave()],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    // Until the next number of its own or the end of the line.
    context(
        "after a radix",
        Normal,
        &[
            rule(r"\b\d+\.\d*(?:[eE][-+]?\d+)?", Float).leave(),
            rule(r"\b\d+", Number).leave(),
        ],
    )
    .line_end(Go::Leave(1)),
    context(
        "defined name",
        Function,
        &[
            rule(r#"\s*[^\s()";'`,:#]+\s*"#, Function).leave(),
            rule(r"\s+", Function).leave(),
        ],
    )
    .otherwise(Go::Leave(1))
    .line_end(Go::Leave(1)),
    context(
        "string",
        String,
        &[
            rule(r#"\\[abefnrtv"'?\\]"#, SpecialChar),
            rule("\"", String).leave(),
        ],
    ),
    line_comment("line comment"),
    block_comment("comment", &[rule(r"\|#", Comment).leave()]),
])
.separators("()\";'`,");
