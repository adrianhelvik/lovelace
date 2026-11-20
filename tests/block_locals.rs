//! A block with its own locals gives the same value wherever it is written:
//! as an operand, an argument, an element, inside a loop, a lambda or a match,
//! and as a stage of a signal chain.

use lovelace::hir::lower::LowerCtx;
use lovelace::{compile, Parser, Value, VM};

/// Run `definitions`, then `let result = <expression>`, and return `result`.
fn value_of(definitions: &str, expression: &str) -> Value {
    let source = format!("{definitions}\nlet result = {expression}\n");
    let parsed = Parser::parse(&source);
    assert!(parsed.errors.is_empty(), "the program must parse: {:?}\n{source}", parsed.errors);
    let program = LowerCtx::new().lower_program(&parsed.ast.unwrap()).unwrap_or_else(|e| panic!("lowering failed: {e:?}\n{source}"));
    let chunk = compile(&program).unwrap_or_else(|e| panic!("compiling failed: {e:?}\n{source}"));
    let mut vm = VM::new();
    vm.run(&chunk).unwrap_or_else(|e| panic!("running failed: {e:?}\n{source}"));
    vm.get_global("result").cloned().expect("the program must define `result`")
}

fn number(definitions: &str, expression: &str) -> f64 {
    let value = value_of(definitions, expression);
    value.as_float().unwrap_or_else(|| panic!("`{expression}` must give a number, it gave {value:?}"))
}

fn assert_number(definitions: &str, expression: &str, expected: f64) {
    let got = number(definitions, expression);
    assert!((got - expected).abs() < 1e-9, "`{expression}` must be {expected}, it is {got}");
}

fn assert_bool(expression: &str, expected: bool) {
    match value_of("", expression) {
        Value::Bool(got) => assert_eq!(got, expected, "`{expression}` must be {expected}"),
        other => panic!("`{expression}` must give a bool, it gave {other:?}"),
    }
}

/// `{ let x = <value>\n x }`
fn block(value: &str) -> String {
    format!("{{ let x = {value}\n x }}")
}

#[test]
fn a_block_is_the_right_and_the_left_operand_of_every_arithmetic_operator() {
    for (op, left, right, expected) in [
        ("+", 7.0, 2.0, 9.0),
        ("-", 7.0, 2.0, 5.0),
        ("*", 7.0, 2.0, 14.0),
        ("/", 8.0, 2.0, 4.0),
        ("%", 7.0, 2.0, 1.0),
        ("^", 2.0, 3.0, 8.0),
    ] {
        assert_number("", &format!("{left} {op} {}", block(&right.to_string())), expected);
        assert_number("", &format!("{} {op} {right}", block(&left.to_string())), expected);
        assert_number("", &format!("{} {op} {}", block(&left.to_string()), block(&right.to_string())), expected);
    }
}

#[test]
fn a_block_is_an_operand_of_every_comparison() {
    for (op, expected) in [("==", false), ("!=", true), ("<", true), ("<=", true), (">", false), (">=", false)] {
        assert_bool(&format!("1 {op} {}", block("2")), expected);
        assert_bool(&format!("{} {op} 2", block("1")), expected);
    }
}

#[test]
fn a_block_is_a_call_argument_at_every_position() {
    let f = "fn f(a, b, c) { a * 100 + b * 10 + c }";
    assert_number(f, &format!("f({}, 2, 3)", block("1")), 123.0);
    assert_number(f, &format!("f(1, {}, 3)", block("2")), 123.0);
    assert_number(f, &format!("f(1, 2, {})", block("3")), 123.0);
    assert_number(f, &format!("10 + f(1, 2, {})", block("3")), 133.0);
}

#[test]
fn a_block_is_an_array_element_and_an_object_field() {
    assert_number("", &format!("[1, {}, 3][1]", block("2")), 2.0);
    assert_number("", &format!("[1, 2, {}][2]", block("3")), 3.0);
    assert_number("", &format!("{{ a: 1, b: {} }}.b", block("2")), 2.0);
}

#[test]
fn a_block_is_an_if_condition_and_an_if_branch() {
    assert_number("", "5 + if { let x = 1\n x > 0 } { 10 } else { 20 }", 15.0);
    assert_number("", &format!("5 + if true {{ {} }} else {{ 0 }}", block("2")), 7.0);
    assert_number("", &format!("5 + if false {{ 0 }} else {{ {} }}", block("3")), 8.0);
}

#[test]
fn nested_blocks_each_with_locals() {
    assert_number("", "1 + { let a = 2\n a + { let b = 3\n a * b } }", 9.0);
    assert_number("", "100 + { let a = 1\n { let b = 2\n { let c = 3\n a + b + c } } }", 106.0);
}

#[test]
fn a_block_inside_a_loop_body() {
    let g = "fn g() { var s = 0\n for i in 0..3 { s = s + { let t = i * 2\n t } }\n s }";
    assert_number(g, "g()", 6.0);
    assert_number(g, "1 + g()", 7.0);
    assert_number("", "10 + { var s = 0\n for i in 0..4 { s = s + i }\n s }", 16.0);
    assert_number("", "10 + { var s = 0\n for v in [1, 2, 3] { let w = v * 10\n s = s + w }\n s }", 70.0);
}

#[test]
fn a_block_inside_a_lambda_body_and_a_lambda_that_captures_a_block_local() {
    assert_number("let h = fn(a) { 1 + { let x = a\n x * 2 } }", "h(5)", 11.0);
    assert_number("", "1 + { let x = 4\n let f = fn() { x }\n f() }", 5.0);
    assert_number("", "1 + { let x = 4\n let f = fn() { x + 1 }\n f() + x }", 10.0);
}

#[test]
fn a_block_inside_a_match_arm_and_a_match_inside_an_expression() {
    let m = "fn m(v) { 1 + match v { 1 -> { let x = 10\n x }\n _ -> 0 } }";
    assert_number(m, "m(1)", 11.0);
    assert_number(m, "m(2)", 1.0);
    assert_number("", "2 * match 3 { n -> n + 1 }", 8.0);
}

#[test]
fn a_block_local_shadows_an_outer_local() {
    assert_number("fn sh() { let x = 1\n x + { let x = 10\n x } + x }", "sh()", 12.0);
}

#[test]
fn a_block_reads_an_outer_local_and_a_parameter() {
    assert_number("fn op(p) { let o = 3\n 100 + { let y = 4\n o * y + p } }", "op(5)", 117.0);
}

#[test]
fn break_continue_and_return_leave_the_stack_clean() {
    let br = "fn br() { var s = 0\n for i in 0..10 { let d = i * 2\n if i == 3 { break }\n s = s + d }\n s }";
    assert_number(br, "1 + br()", 7.0);
    let co = "fn co() { var s = 0\n for i in 0..6 { let d = i\n if d % 2 == 1 { continue }\n s = s + d }\n s }";
    assert_number(co, "1 + co()", 7.0);
    let er = "fn er(a) { 1 + { let x = a\n if x > 5 { return 100 }\n x } }";
    assert_number(er, "er(2)", 3.0);
    assert_number(er, "er(9)", 100.0);
    assert_number(er, "er(9) + er(2)", 103.0);
}

#[test]
fn a_block_at_the_top_level() {
    assert_number("", &format!("5 * {}", block("3")), 15.0);
    assert_number("", &block("4"), 4.0);
}

#[test]
fn a_block_as_a_stage_of_a_chain_sounds_like_the_stage_written_inline() {
    let song = |chain: &str| {
        format!(
            "synth S = {chain}\n\
             pattern p {{ C4:4 }}\n\
             track t {{ S plays p }}\n\
             section m {{ t }}\n\
             song s {{ section m {{ t }} }}\n\
             play(s)"
        )
    };
    let envelope = "adsr(0.001, 0.01, 1, 0.01)";
    let render = |chain: &str| lovelace::debug::render_to_samples(&song(chain), 1.0).expect("render");
    let blocked = render(&format!("saw(@pitch) -> {{ let c = 80\n lpf(c) }} -> {envelope}"));
    let inline = render(&format!("saw(@pitch) -> lpf(80) -> {envelope}"));
    let difference = blocked.iter().zip(&inline).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(difference < 1e-6, "the block stage must sound like lpf(80), difference {difference}");
}

// ── `match`, and leaving a loop from inside an expression ─────────────────

#[test]
fn break_and_continue_drop_the_values_an_expression_was_still_using() {
    assert_number("", "100 + {\n for i in 0..3 {\n match i { x -> { break } }\n }\n 7\n}", 107.0);
    assert_number("", "100 + {\n for i in 0..3 {\n match i { x -> { continue } }\n }\n 7\n}", 107.0);
    assert_number("", "100 + {\n for i in 0..3 {\n 8 + { break }\n }\n 7\n}", 107.0);
    assert_number("", "100 + {\n for i in 0..3 {\n 8 + { continue }\n }\n 7\n}", 107.0);
    assert_number("", "100 + {\n var i = 0\n while i < 5 {\n i = i + 1\n 2 * (3 + { if i < 3 { continue }\n break })\n }\n i\n}", 103.0);
    assert_number("", "100 + {\n for x in [1, 2, 3] {\n [1, 2, match x { 2 -> { break }\n _ -> 0 }]\n }\n 7\n}", 107.0);
}

#[test]
fn a_match_in_arithmetic_in_a_loop_with_break_and_continue() {
    let total = "{\n var total = 0\n for i in 0..10 {\n total = total + 10 * match i {\n 1 -> { continue }\n 4 -> { break }\n n if n % 2 == 0 -> n\n _ -> 1\n }\n }\n total\n}";
    // 0 adds 0, 1 is skipped, 2 adds 20, 3 adds 10, and 4 stops the loop.
    assert_number("", &format!("1000 + {total}"), 1030.0);
    assert_number(&format!("fn f() {{ 1000 + {total} }}"), "f()", 1030.0);
}

#[test]
fn a_guard_on_each_kind_of_arm() {
    assert_number("", "100 + match 2 {\n 1 if true -> 10\n 2 -> 20\n _ -> 30\n}", 120.0);
    assert_number("", "100 + match 2 {\n 2 if false -> 10\n 2 -> 20\n _ -> 30\n}", 120.0);
    assert_number("", "100 + match 2 {\n 1 | 2 if false -> 10\n 1 | 2 -> 20\n _ -> 30\n}", 120.0);
    assert_number("", "100 + match 3 {\n 1 | 2 if true -> 10\n _ -> 30\n}", 130.0);
    assert_number("", "100 + match 2 {\n n if n > 5 -> 10\n n if n > 1 -> n * 10\n _ -> 30\n}", 120.0);
    assert_number("", "100 + match 2 {\n _ if false -> 10\n _ -> 20\n}", 120.0);
}

#[test]
fn a_match_with_no_matching_arm_gives_none() {
    assert!(matches!(value_of("", "match 9 {\n 1 -> 10\n 2 -> 20\n}"), Value::None));
    assert!(matches!(value_of("", "[1, match 9 {\n 1 -> 10\n 2 if true -> 20\n _ if false -> 30\n}][1]"), Value::None));
}

#[test]
fn nested_matches() {
    assert_number("", "100 + match 1 {\n 1 -> 10 * match 2 {\n 2 if false -> 1\n 2 -> 3\n _ -> 4\n }\n _ -> 0\n}", 130.0);
    assert_number("", "100 + match 1 {\n a -> match a + 1 {\n b -> a * 10 + b\n }\n}", 112.0);
    assert_number("", "100 + match match 2 { 2 -> 5\n _ -> 6 } {\n 5 -> 50\n _ -> 60\n}", 150.0);
}

#[test]
fn a_closure_captures_a_match_binding() {
    assert_number("fn f() { match 7 { x -> fn() { x } } }", "f()()", 7.0);
    assert_number(
        "fn f(v) { match v { 1 -> fn() { 0 }\n y if y > 5 -> fn() { y * 2 }\n z -> fn() { z + 100 } } }",
        "f(6)() + f(2)()",
        114.0,
    );
    assert_number("", "100 + match 3 { x -> { let g = fn() { x + 1 }\n g() } }", 104.0);
    assert_number("fn f() { match 1 { a -> match 2 { b -> fn() { a * 10 + b } } } }", "f()()", 12.0);
}

// ── A runtime error in a call ──────────────────────────────────────────────

#[test]
fn a_closure_that_escaped_before_a_runtime_error_keeps_its_value() {
    let source = "var saved = fn() { 0 }\nfn bad() {\n let x = 7\n saved = fn() { x }\n 1 + \"bad\"\n}\n";
    let parsed = Parser::parse(source);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    let chunk = compile(&LowerCtx::new().lower_program(&parsed.ast.unwrap()).unwrap()).unwrap();
    let mut vm = VM::new();
    vm.run(&chunk).unwrap();
    let Some(Value::Closure(bad)) = vm.get_global("bad").cloned() else { panic!("`bad` must be a function") };
    assert!(vm.call_closure_sync(bad, &[]).is_err(), "`bad` must fail with a runtime error");
    let Some(Value::Closure(saved)) = vm.get_global("saved").cloned() else { panic!("`saved` must be a function") };
    let value = vm.call_closure_sync(saved, &[]).expect("the escaped closure must still run");
    assert_eq!(value.as_float(), Some(7.0), "the escaped closure must still see x = 7, it gave {value:?}");
}
