#![forbid(unsafe_code)]

use loom_compiler::shader::{Expr, Item, Location, Stmt, parse};

fn reject(source: &str, line: u32, column: u32, message: &str) {
    let failure = parse(source).unwrap_err();
    assert_eq!(failure.loc, Location { line, column });
    assert_eq!(failure.message, message);
}

#[test]
fn shader_syntax_preserves_precedence_and_locations() {
    let syntax =
        parse("constant uint mask = 0xFFFFu;\nLOOM_FILL(ring) {\n return a + b * c ? d.xyz : tex.sample(u, p);\n}")
            .unwrap();
    assert_eq!(syntax.items.len(), 2);
    assert!(matches!(syntax.expressions[0].kind, Expr::Int(65535, true)));
    let Item::Entry { kind: loom_shader_program::Kind::Fill, name: "ring", body, .. } = &syntax.items[1] else {
        panic!()
    };
    let Stmt::Return(Some(value)) = syntax.statements[body[0]].kind else { panic!() };
    let expression = &syntax.expressions[value];
    assert_eq!(expression.loc, Location { line: 3, column: 9 });
    let Expr::Ternary(condition, yes, no) = expression.kind else { panic!() };
    let Expr::Binary("+", _, product) = syntax.expressions[condition].kind else { panic!() };
    assert!(matches!(syntax.expressions[product].kind, Expr::Binary("*", _, _)));
    assert!(matches!(syntax.expressions[yes].kind, Expr::Member(_, "xyz")));
    assert!(matches!(&syntax.expressions[no].kind,Expr::Method(_,"sample",args) if args.len()==2));
}

#[test]
fn shader_helpers_and_control_flow() {
    let source = "static inline float scale(thread const float2 &a, int i){ return a[i]; }
LOOM_FILL(f) {
    float v[2] = { .5h, 3e-2f };
    for (int i=0;i<2;++i) { if(v[i]==0.) continue; else v[i]*=2; }
    return half4(v[0]);
}";
    let syntax = parse(source).unwrap();
    assert!(matches!(&syntax.items[0],Item::Function{params,..} if params.len()==2 && params[0].reference));
    assert!(syntax.statements.iter().any(|s| matches!(s.kind, Stmt::Loop { .. })));
    assert!(syntax.statements.iter().any(|s| matches!(s.kind, Stmt::Branch(..))));
}

#[test]
fn shader_lexical_limits_and_locations() {
    reject(&" ".repeat(262145), 1, 1, "a shader is at most 256 KB of source");
    assert!(parse(&" ".repeat(262144)).is_ok());
    reject(&";".repeat(65537), 1, 65538, "a shader has at most 65536 tokens");
    assert!(parse(&";".repeat(65536)).is_ok());
    reject(&"a".repeat(65), 1, 66, "identifiers are at most 64 characters");
    reject("/* ♥\nabc", 2, 4, "unterminated comment");
    reject("/* ♥ */\n  #include", 2, 3, "preprocessor lines (#include, #define, …) are not part of Loom shaders");
    for (source, message) in [
        ("0x", "expected hexadecimal digits"),
        ("0x100000000", "integer literal is out of range"),
        ("1.1e-", "expected exponent digits"),
        ("2.3ff", "unexpected suffix on number 2.3"),
        ("19abc", "unexpected suffix on an integer literal"),
        ("4294967296", "integer literal 4294967296 is out of range"),
        ("1e90", "float literal 1e90 is out of range"),
    ] {
        reject(&format!("  {source}"), 1, 3, message);
    }
}

#[test]
fn shader_parser_limits() {
    reject(
        "LOOM_FILL(f){while(true){}}",
        1,
        14,
        "while loops are not part of Loom shaders; use a for loop with a constant bound and break",
    );
    reject("void f(float *x) {}", 1, 14, "pointers are not part of Loom shaders");
    reject("LOOM_FILL(f){return 1}", 1, 22, "expected ; before }");
    for (source, message) in [
        (format!("LOOM_FILL(f){{return {}0;}}", "!".repeat(100)), "shader code is nested too deeply"),
        (format!("LOOM_FILL(f){{return a{};}}", ".x".repeat(17)), "too many member accesses in one expression"),
        (format!("LOOM_FILL(f){{return g({}0);}}", "1,".repeat(16)), "a call takes at most 16 arguments"),
        (format!("constant int x[257]={{{}0}};", "1,".repeat(256)), "an initializer has at most 256 values"),
        (format!("float f({}int a){{return 0;}}", "int b,".repeat(16)), "a function takes at most 16 parameters"),
    ] {
        assert_eq!(parse(&source).unwrap_err().message, message);
    }
}

#[test]
fn a_left_associative_chain_has_flat_storage() {
    let source = format!("LOOM_FILL(f){{return {}1;}}", "1+".repeat(30_000));
    let tree = parse(&source).unwrap();
    assert_eq!(tree.expressions.len(), 60_001);
}
