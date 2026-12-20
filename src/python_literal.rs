//! Evaluate only the AST forms accepted by Python's ast.literal_eval.
use super::{DocError, DocResult, Value};
use num_bigint::BigUint;
use ruff_python_ast::{self as ast, token::TokenKind as Tok};
use ruff_python_parser::{Mode, escape_sequence_ranges, lexer, parse_module};
use std::collections::{HashMap, HashSet};

const MAX_NESTING: usize = 128;
const MAX_TOKENS: usize = 100_000;
const MAX_EXPRESSION_TOKENS: usize = 256;
const MAX_STATEMENT_TOKENS: usize = 1024;
const MAX_FSTRING_BYTES: usize = 4096;
const MAX_FSTRING_COMPLEXITY: usize = 128;
const MAX_NUMBER_BYTES: usize = 4096;
const MAX_ELIF_TOKENS: usize = 128;

// Validate the versioned lexer's token stream before constructing any recursive
// AST. Literal evaluation alone is too late to protect parser/AST drop stacks.
fn bounded_tokens(text: &str) -> DocResult<()> {
    struct Scope {
        closing: u8,
        tokens: usize,
    }
    let mut scopes = vec![Scope {
        closing: 0,
        tokens: 0,
    }];
    let mut indentation = 0_usize;
    let mut statement_tokens = 0_usize;
    let mut active_tokens = 0_usize;
    let mut elif_tokens = 0_usize;
    let mut strings = Vec::new();
    let mut tokens = 0;
    let mut lexer = lexer::lex(text, Mode::Module);
    loop {
        let token = lexer.next_token();
        let range = lexer.current_range();
        match token {
            Tok::EndOfFile => break,
            Tok::Unknown => return Err(invalid()),
            Tok::Comment | Tok::NonLogicalNewline => continue,
            _ => {}
        }
        tokens += 1;
        if tokens > MAX_TOKENS {
            return Err(DocError::new(
                "Python documentation source exceeds 100000 tokens",
            ));
        }
        if matches!(token, Tok::Elif) {
            elif_tokens += 1;
            // Keep the module-wide limit even for flat chains.
            if elif_tokens > MAX_ELIF_TOKENS {
                return Err(DocError::new(
                    "Python documentation limit: source exceeds 128 elif clauses",
                ));
            }
        }
        if matches!(token, Tok::Int | Tok::Float | Tok::Complex)
            && usize::from(range.len()) > MAX_NUMBER_BYTES
        {
            return Err(DocError::new(
                "Python documentation numeric token exceeds 4096 bytes",
            ));
        }
        // Ruff exposes interpolations as tokens. Bound the raw body as well,
        // including nested format specifications and template strings.
        if matches!(token, Tok::FStringStart | Tok::TStringStart) {
            strings.push(usize::from(range.end()));
        } else if matches!(token, Tok::FStringEnd | Tok::TStringEnd) {
            let start = strings.pop().ok_or_else(invalid)?;
            let value = &text[start..usize::from(range.start())];
            let punctuation = value
                .bytes()
                .filter(|c| b",.:!=<>^|&~%/*-+][)(}{".contains(c))
                .count();
            if value.len() > MAX_FSTRING_BYTES
                || punctuation > MAX_FSTRING_COMPLEXITY
                || value.split_whitespace().count() > MAX_FSTRING_COMPLEXITY
            {
                return Err(DocError::new(
                    "Python documentation f-string exceeds 4096 bytes or 128 punctuation marks/words",
                ));
            }
        }
        if matches!(token, Tok::Newline | Tok::Semi) {
            statement_tokens = 0;
        } else {
            statement_tokens += 1;
            if statement_tokens > MAX_STATEMENT_TOKENS {
                return Err(DocError::new(
                    "Python documentation statement exceeds 1024 tokens",
                ));
            }
        }
        match &token {
            Tok::Indent => {
                indentation += 1;
                if indentation > MAX_NESTING {
                    return Err(DocError::new(
                        "Python documentation indentation exceeds 128 levels",
                    ));
                }
            }
            Tok::Dedent => indentation = indentation.saturating_sub(1),
            Tok::Comma | Tok::Semi | Tok::Newline => {
                let scope = scopes.last_mut().expect("root scope");
                active_tokens -= scope.tokens;
                scope.tokens = 0;
            }
            Tok::Rpar | Tok::Rsqb | Tok::Rbrace => {
                let closing = match &token {
                    Tok::Rpar => b')',
                    Tok::Rsqb => b']',
                    _ => b'}',
                };
                if scopes.len() == 1 {
                    return Err(invalid());
                }
                let scope = scopes.pop().expect("delimiter scope");
                if scope.closing != closing {
                    return Err(invalid());
                }
                active_tokens -= scope.tokens;
            }
            _ => {
                scopes.last_mut().expect("root scope").tokens += 1;
                active_tokens += 1;
                if active_tokens > MAX_EXPRESSION_TOKENS {
                    return Err(DocError::new(
                        "Python documentation expression exceeds 256 active tokens",
                    ));
                }
                let closing = match &token {
                    Tok::Lpar => Some(b')'),
                    Tok::Lsqb => Some(b']'),
                    Tok::Lbrace => Some(b'}'),
                    _ => None,
                };
                if let Some(closing) = closing {
                    if scopes.len() > MAX_NESTING {
                        return Err(DocError::new(
                            "Python documentation delimiter nesting exceeds 128 levels",
                        ));
                    }
                    scopes.push(Scope { closing, tokens: 0 });
                }
            }
        }
    }
    if scopes.len() != 1 || !strings.is_empty() {
        return Err(invalid());
    }
    Ok(())
}

fn invalid() -> DocError {
    DocError::new("Python documentation symbol is missing or is not a literal")
}

pub(super) fn parse(text: &str, symbol: &str) -> DocResult<Value> {
    bounded_tokens(text)?;
    let module = parse_module(text).map_err(|_| invalid())?;
    for statement in module.suite() {
        if let ast::Stmt::Assign(assign) = statement
            && assign
                .targets
                .iter()
                .any(|target| matches!(target, ast::Expr::Name(name) if name.id.as_str() == symbol))
        {
            return literal(text, &assign.value, 0);
        }
    }
    Err(invalid())
}

// Ruff keeps the original spelling of non-decimal integers above u64.
// Canonical decimal digits are needed for JSON, key equality and ordering.
fn decimal_integer(value: &ast::Int) -> DocResult<String> {
    let text = value.to_string();
    let radix = match text.as_bytes() {
        [b'0', b'x' | b'X', ..] => 16,
        [b'0', b'o' | b'O', ..] => 8,
        [b'0', b'b' | b'B', ..] => 2,
        _ => return Ok(text),
    };
    BigUint::parse_bytes(text[2..].replace('_', "").as_bytes(), radix)
        .map(|integer| integer.to_str_radix(10))
        .ok_or_else(invalid)
}

fn numeric(expression: &ast::Expr) -> DocResult<Value> {
    let (operand, negative) = match expression {
        ast::Expr::UnaryOp(unary) => match unary.op {
            ast::UnaryOp::UAdd => (unary.operand.as_ref(), false),
            ast::UnaryOp::USub => (unary.operand.as_ref(), true),
            _ => return Err(invalid()),
        },
        _ => (expression, false),
    };
    let ast::Expr::NumberLiteral(number) = operand else {
        return Err(invalid());
    };
    let signed = |value: f64| if negative { -value } else { value };
    Ok(match &number.value {
        ast::Number::Int(value) => {
            let mut digits = decimal_integer(value)?;
            if negative && digits != "0" {
                digits.insert(0, '-');
            }
            Value::Integer(digits)
        }
        ast::Number::Float(value) => Value::Float(signed(*value)),
        ast::Number::Complex { real, imag } => Value::Complex(signed(*real), signed(*imag)),
    })
}

#[derive(Hash, PartialEq, Eq)]
enum Key {
    None,
    Integer(String),
    Float(u64),
    Complex(Box<Key>, Box<Key>),
    String(String),
    Bytes(Vec<u8>),
    Tuple(Vec<Key>),
    Ellipsis,
}
fn float_key(value: f64) -> Key {
    if value.is_finite() && value.fract() == 0.0 {
        Key::Integer(super::integral_digits(value))
    } else {
        Key::Float(value.to_bits())
    }
}
fn hash_key(value: &Value) -> DocResult<Key> {
    Ok(match value {
        Value::Null => Key::None,
        Value::Bool(value) => Key::Integer(if *value { "1" } else { "0" }.into()),
        Value::Integer(value) => Key::Integer(value.clone()),
        Value::Float(value) => float_key(*value),
        Value::Complex(real, imag) if *imag == 0.0 => float_key(*real),
        Value::Complex(real, imag) => {
            Key::Complex(Box::new(float_key(*real)), Box::new(float_key(*imag)))
        }
        Value::String(value) => Key::String(value.clone()),
        Value::Bytes(value) => Key::Bytes(value.clone()),
        Value::Tuple(values) => Key::Tuple(values.iter().map(hash_key).collect::<DocResult<_>>()?),
        Value::Ellipsis => Key::Ellipsis,
        _ => return Err(invalid()),
    })
}

// Rust strings cannot contain lone surrogates. Ruff decodes them as U+FFFD,
// which would silently merge distinct Python dictionary keys.
fn string_value(text: &str, value: &ast::StringLiteralValue) -> DocResult<Value> {
    for part in value {
        if part.contains(char::REPLACEMENT_CHARACTER) {
            for range in escape_sequence_ranges(text, part.content_range(), part.flags.into()) {
                let escape = &text[range];
                if let Some(digits) = escape
                    .strip_prefix("\\u")
                    .or_else(|| escape.strip_prefix("\\U"))
                    && matches!(u32::from_str_radix(digits, 16), Ok(0xd800..=0xdfff))
                {
                    return Err(DocError::new(
                        "Python documentation strings cannot contain surrogate code points",
                    ));
                }
            }
        }
    }
    Ok(Value::String(value.to_str().to_owned()))
}

fn literal(text: &str, expression: &ast::Expr, depth: usize) -> DocResult<Value> {
    if depth > MAX_NESTING {
        return Err(DocError::new("Documentation literal nesting exceeds limit"));
    }
    match expression {
        ast::Expr::NoneLiteral(_) => Ok(Value::Null),
        ast::Expr::BooleanLiteral(value) => Ok(Value::Bool(value.value)),
        ast::Expr::StringLiteral(value) => string_value(text, &value.value),
        ast::Expr::BytesLiteral(value) => Ok(Value::Bytes(value.value.bytes().collect())),
        ast::Expr::EllipsisLiteral(_) => Ok(Value::Ellipsis),
        ast::Expr::NumberLiteral(_) | ast::Expr::UnaryOp(_) => numeric(expression),
        ast::Expr::List(items) => Ok(Value::List(
            items
                .elts
                .iter()
                .map(|item| literal(text, item, depth + 1))
                .collect::<DocResult<_>>()?,
        )),
        ast::Expr::Tuple(items) => Ok(Value::Tuple(
            items
                .elts
                .iter()
                .map(|item| literal(text, item, depth + 1))
                .collect::<DocResult<_>>()?,
        )),
        ast::Expr::Set(items) => {
            let mut values = Vec::new();
            let mut keys = HashSet::new();
            for item in &items.elts {
                let item = literal(text, item, depth + 1)?;
                if keys.insert(hash_key(&item)?) {
                    values.push(item);
                }
            }
            Ok(Value::Set(values))
        }
        ast::Expr::Dict(dictionary) => {
            let mut values: Vec<(Value, Value)> = Vec::new();
            let mut keys: HashMap<Key, usize> = HashMap::new();
            for ast::DictItem { key, value } in &dictionary.items {
                let key = literal(text, key.as_ref().ok_or_else(invalid)?, depth + 1)?;
                let hash = hash_key(&key)?;
                let value = literal(text, value, depth + 1)?;
                if let Some(index) = keys.get(&hash) {
                    values[*index].1 = value;
                } else {
                    keys.insert(hash, values.len());
                    values.push((key, value));
                }
            }
            Ok(Value::Map(values))
        }
        ast::Expr::Call(call)
            if call.arguments.is_empty()
                && matches!(call.func.as_ref(), ast::Expr::Name(name) if name.id.as_str() == "set") =>
        {
            Ok(Value::Set(Vec::new()))
        }
        ast::Expr::BinOp(binary)
            if matches!(binary.op, ast::Operator::Add | ast::Operator::Sub) =>
        {
            // literal_eval permits only a signed real number +/- an unsigned
            // complex constant, not general arithmetic or chained additions.
            let real = match numeric(&binary.left)? {
                Value::Integer(value) => value
                    .parse::<f64>()
                    .ok()
                    .filter(|value| value.is_finite())
                    .ok_or_else(invalid)?,
                Value::Float(value) => value,
                _ => return Err(invalid()),
            };
            let ast::Expr::NumberLiteral(right) = binary.right.as_ref() else {
                return Err(invalid());
            };
            let ast::Number::Complex {
                real: right_real,
                imag,
            } = &right.value
            else {
                return Err(invalid());
            };
            if binary.op == ast::Operator::Add {
                Ok(Value::Complex(real + right_real, *imag))
            } else {
                Ok(Value::Complex(real - right_real, -imag))
            }
        }
        _ => Err(invalid()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modern_module_syntax_does_not_expand_the_literal_allowlist() {
        let module = r#"
type Alias[T] = list[T]
def describe[T](items: Alias[T]):
    return f"{items[0]["version"]:{width}}"
template = t"{name}"
X = (r"a" "b", b"\x41" b"\x42", '\N{SNOWMAN}')
"#;
        assert_eq!(
            parse(module, "X").unwrap(),
            Value::Tuple(vec![
                Value::String("ab".into()),
                Value::Bytes(b"AB".to_vec()),
                Value::String("☃".into())
            ])
        );
        assert!(parse(module, "template").is_err());
        assert!(parse("X = 1\nY = f'{missing'\n", "X").is_err());
        assert!(parse("X = set(value=1)", "X").is_err());
    }

    #[test]
    fn surrogate_escapes_cannot_merge_keys_with_the_replacement_character() {
        for escape in [r"\ud800", r"\U0000DFFF"] {
            let source = format!(r"X = {{'{escape}': 1, '\ufffd': 2}}");
            assert!(
                parse(&source, "X")
                    .unwrap_err()
                    .message
                    .contains("surrogate")
            );
        }
        assert_eq!(
            parse(r"X = '\ufffd\\ud800' r'\ud800'", "X").unwrap(),
            Value::String("\u{fffd}\\ud800\\ud800".into())
        );
    }

    #[test]
    fn large_radix_literals_share_exact_decimal_keys() {
        let source = format!(
            "X = {{0X_1_0000_0000_0000_0000: 1, 0b1{}: 2, 0o2{}: 3, 18446744073709551616.0: 4, 18446744073709551617: 5}}",
            "0".repeat(64),
            "0".repeat(21)
        );
        assert_eq!(
            parse(&source, "X").unwrap(),
            Value::Map(vec![
                (
                    Value::Integer("18446744073709551616".into()),
                    Value::Integer("4".into())
                ),
                (
                    Value::Integer("18446744073709551617".into()),
                    Value::Integer("5".into())
                ),
            ])
        );
        assert_eq!(
            parse("X = {-0, -0.0, False, -0j, 1, True, 1.0, 1+0j}", "X").unwrap(),
            Value::Set(vec![Value::Integer("0".into()), Value::Integer("1".into())])
        );
        assert!(parse(&format!("X = {} + 1j", "9".repeat(400)), "X").is_err());
    }

    #[test]
    fn numeric_hash_and_order_agree_at_binary_precision_boundaries() {
        for exponent in [53, 63, 64, 127, 512, 1023] {
            let power = BigUint::from(1u8) << exponent as usize;
            let float = Value::Float(2.0_f64.powi(exponent));
            let complex = Value::Complex(2.0_f64.powi(exponent), -0.0);
            for n in [&power - 1u8, power.clone(), &power + 1u8] {
                let integer = Value::Integer(n.to_string());
                for other in [&float, &complex] {
                    assert_eq!(
                        hash_key(&integer).unwrap() == hash_key(other).unwrap(),
                        n == power
                    );
                    assert_eq!(
                        super::super::total_compare_keys(&integer, other),
                        n.cmp(&power)
                    );
                }
            }
        }
    }

    fn elif_source(count: usize) -> String {
        format!(
            "if False:\n    pass\n{}X = 1\n",
            "elif False:\n    pass\n".repeat(count)
        )
    }

    #[test]
    fn lexer_preflight_rejects_flat_elif_recursion_before_ast_construction() {
        assert!(bounded_tokens(&elif_source(128)).is_ok());
        assert!(
            bounded_tokens(&elif_source(129))
                .unwrap_err()
                .message
                .contains("128 elif")
        );
        assert!(
            bounded_tokens(&elif_source(10_000))
                .unwrap_err()
                .message
                .contains("128 elif")
        );
    }

    #[test]
    fn symbol_parser_reports_elif_bounds_without_a_cli_or_subprocess() {
        assert!(
            parse(&elif_source(129), "X")
                .unwrap_err()
                .message
                .contains("128 elif")
        );
        assert_eq!(
            parse("TEXT = 'elif elif'\n# elif\nX = 1\n", "X").unwrap(),
            Value::Integer("1".into())
        );
    }
}
