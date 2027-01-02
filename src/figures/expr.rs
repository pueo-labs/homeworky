//! A small, safe evaluator for formulas in one variable, `x`.
//!
//! It reads numbers, `+ - * / ^`, parentheses, `pi`, `e` and a fixed list of functions. There are
//! no names to look up and nothing to call, so a formula can only ever produce a number.

const MAX_CHARS: usize = 200;
const MAX_DEPTH: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Func {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Sqrt,
    Cbrt,
    Abs,
    Ln,
    Log,
    Exp,
    Floor,
    Ceil,
}

const FUNCS: [(&str, Func); 20] = [
    ("sin", Func::Sin),
    ("cos", Func::Cos),
    ("tan", Func::Tan),
    ("asin", Func::Asin),
    ("acos", Func::Acos),
    ("atan", Func::Atan),
    ("arcsin", Func::Asin),
    ("arccos", Func::Acos),
    ("arctan", Func::Atan),
    ("sinh", Func::Sinh),
    ("cosh", Func::Cosh),
    ("tanh", Func::Tanh),
    ("sqrt", Func::Sqrt),
    ("cbrt", Func::Cbrt),
    ("abs", Func::Abs),
    ("ln", Func::Ln),
    ("log", Func::Log),
    ("exp", Func::Exp),
    ("floor", Func::Floor),
    ("ceil", Func::Ceil),
];

#[derive(Clone, Debug)]
enum Node {
    Number(f64),
    X,
    Neg(Box<Node>),
    Call(Func, Box<Node>),
    Op(char, Box<Node>, Box<Node>),
}

/// A parsed formula.
#[derive(Clone, Debug)]
pub(super) struct Expr(Node);

impl Expr {
    /// Parses a formula such as `x^2 - 4`, `2sin(x)` or `y = 3x + 1`.
    pub(super) fn parse(raw: &str) -> Result<Self, String> {
        if raw.chars().count() > MAX_CHARS {
            return Err(format!("the formula is longer than {MAX_CHARS} characters"));
        }
        let text = normalize(raw);
        let body = ["y=", "f(x)=", "g(x)=", "h(x)="]
            .iter()
            .find_map(|p| text.strip_prefix(p))
            .unwrap_or(&text);
        let mut parser = Parser {
            tokens: tokenize(body)?,
            pos: 0,
        };
        let node = parser.sum(0)?;
        match parser.peek() {
            None => Ok(Self(node)),
            Some(Token::Sym(')')) => Err("there is a \")\" without a \"(\"".into()),
            Some(t) => Err(format!("{} was not expected there", t.show())),
        }
    }

    /// Value at `x`. Returns NaN where the formula has no real value.
    pub(super) fn eval(&self, x: f64) -> f64 {
        eval(&self.0, x)
    }

    pub(super) fn uses_variable(&self) -> bool {
        uses_x(&self.0)
    }
}

/// Removes spaces and turns typeset symbols into the plain ones.
fn normalize(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut last_digit_gap = false;
    for c in raw.chars() {
        if c.is_whitespace() {
            // Keep `1 2` an error instead of reading it as 12.
            last_digit_gap = out.ends_with(|d: char| d.is_ascii_digit());
            continue;
        }
        if last_digit_gap && c.is_ascii_digit() {
            out.push(' ');
        }
        last_digit_gap = false;
        match c {
            '\u{2212}' => out.push('-'),
            '\u{d7}' | '\u{b7}' | '\u{22c5}' => out.push('*'),
            '\u{f7}' => out.push('/'),
            '\u{b2}' => out.push_str("^2"),
            '\u{b3}' => out.push_str("^3"),
            '\u{3c0}' => out.push_str("pi"),
            '\u{221a}' => out.push_str("sqrt"),
            'X' => out.push('x'),
            c => out.push(c),
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token {
    Number(f64),
    /// `pi` or `e`, which may follow a number as in `2pi`.
    Const(f64),
    X,
    Func(Func),
    Sym(char),
}

impl Token {
    fn show(self) -> String {
        match self {
            Self::Number(n) => format!("the number {n}"),
            Self::Const(_) => "\"pi\" or \"e\"".into(),
            Self::X => "\"x\"".into(),
            Self::Func(_) => "a function".into(),
            Self::Sym(c) => format!("\"{c}\""),
        }
    }

    fn starts_value(self) -> bool {
        matches!(
            self,
            Self::Number(_) | Self::Const(_) | Self::X | Self::Func(_) | Self::Sym('(')
        )
    }
}

fn tokenize(text: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let start = i;
        if c.is_ascii_digit() || c == '.' {
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let n = word
                .parse()
                .map_err(|_| format!("\"{word}\" is not a number"))?;
            // `2e-3` is a small number to some readers and 2 times e minus 3 to others.
            if let ['e' | 'E', '+' | '-', d, ..] = chars[i..]
                && d.is_ascii_digit()
            {
                return Err(format!(
                    "\"{word}e\" is not clear; write a decimal number, or {word}*e for the constant e"
                ));
            }
            out.push(Token::Number(n));
        } else if c.is_alphabetic() {
            while i < chars.len() && chars[i].is_alphabetic() {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            push_name(&word, &mut out)?;
        } else if "+-*/^()".contains(c) {
            out.push(Token::Sym(c));
            i += 1;
        } else if c == '|' {
            return Err("write abs(x) for an absolute value".into());
        } else if c == ',' {
            return Err("use a point for decimals, as in 2.5".into());
        } else {
            return Err(format!("\"{c}\" is not allowed in a formula"));
        }
    }
    Ok(out)
}

/// Reads a run of letters, such as `sin`, `x`, `xe` or `xsin`.
fn push_name(word: &str, out: &mut Vec<Token>) -> Result<(), String> {
    let mut rest = word;
    while !rest.is_empty() {
        let func = FUNCS
            .iter()
            .filter(|(name, _)| rest == *name)
            .map(|(_, f)| *f)
            .next();
        if let Some(f) = func {
            out.push(Token::Func(f));
            return Ok(());
        }
        rest = if let Some(r) = rest.strip_prefix("pi") {
            out.push(Token::Const(std::f64::consts::PI));
            r
        } else if let Some(r) = rest.strip_prefix('x') {
            out.push(Token::X);
            r
        } else if let Some(r) = rest.strip_prefix('e') {
            out.push(Token::Const(std::f64::consts::E));
            r
        } else {
            return Err(format!(
                "\"{word}\" is not known; use x, pi, e, or a function such as sqrt(x), sin(x), ln(x), abs(x)"
            ));
        };
    }
    Ok(())
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<Token> {
        self.tokens.get(self.pos).copied()
    }

    fn take(&mut self, sym: char) -> bool {
        let hit = self.peek() == Some(Token::Sym(sym));
        if hit {
            self.pos += 1;
        }
        hit
    }

    fn sum(&mut self, depth: usize) -> Result<Node, String> {
        if depth > MAX_DEPTH {
            return Err("the formula is nested too deeply".into());
        }
        let mut left = self.product(depth)?;
        loop {
            let op = if self.take('+') {
                '+'
            } else if self.take('-') {
                '-'
            } else {
                return Ok(left);
            };
            left = Node::Op(op, Box::new(left), Box::new(self.product(depth)?));
        }
    }

    fn product(&mut self, depth: usize) -> Result<Node, String> {
        let mut left = self.signed(depth)?;
        let mut divided = false;
        loop {
            if self.take('*') {
                left = Node::Op('*', Box::new(left), Box::new(self.signed(depth)?));
            } else if self.take('/') {
                left = Node::Op('/', Box::new(left), Box::new(self.signed(depth)?));
                divided = true;
            } else if self.peek().is_some_and(Token::starts_value) {
                // `1/2x` means (1/2)x to some readers and 1/(2x) to others.
                if divided {
                    return Err("it is not clear what is divided; write (1/2)*x or 1/(2*x)".into());
                }
                // `x2` could be x times 2 or x squared.
                if matches!(self.peek(), Some(Token::Number(_))) {
                    return Err(
                        "a number stands right after another value; put * or ^ between them".into(),
                    );
                }
                left = Node::Op('*', Box::new(left), Box::new(self.power(depth)?));
            } else {
                return Ok(left);
            }
        }
    }

    fn signed(&mut self, depth: usize) -> Result<Node, String> {
        if depth > MAX_DEPTH {
            return Err("the formula is nested too deeply".into());
        }
        if self.take('-') {
            return Ok(Node::Neg(Box::new(self.signed(depth + 1)?)));
        }
        if self.take('+') {
            return self.signed(depth + 1);
        }
        self.power(depth)
    }

    fn power(&mut self, depth: usize) -> Result<Node, String> {
        let base = self.atom(depth)?;
        if self.take('^') {
            let exponent = self.signed(depth + 1)?;
            return Ok(Node::Op('^', Box::new(base), Box::new(exponent)));
        }
        Ok(base)
    }

    fn atom(&mut self, depth: usize) -> Result<Node, String> {
        let token = self.peek().ok_or("the formula stops too early")?;
        self.pos += 1;
        match token {
            Token::Number(n) | Token::Const(n) => Ok(Node::Number(n)),
            Token::X => Ok(Node::X),
            Token::Func(f) => {
                if !self.take('(') {
                    return Err("a function needs parentheses, as in sin(x) or (sin(x))^2".into());
                }
                let inner = self.sum(depth + 1)?;
                self.close()?;
                Ok(Node::Call(f, Box::new(inner)))
            }
            Token::Sym('(') => {
                let inner = self.sum(depth + 1)?;
                self.close()?;
                Ok(inner)
            }
            Token::Sym(c) => Err(format!("\"{c}\" was not expected there")),
        }
    }

    fn close(&mut self) -> Result<(), String> {
        if self.take(')') {
            Ok(())
        } else {
            Err("a \")\" is missing".into())
        }
    }
}

fn uses_x(node: &Node) -> bool {
    match node {
        Node::Number(_) => false,
        Node::X => true,
        Node::Neg(a) | Node::Call(_, a) => uses_x(a),
        Node::Op(_, a, b) => uses_x(a) || uses_x(b),
    }
}

fn eval(node: &Node, x: f64) -> f64 {
    match node {
        Node::Number(n) => *n,
        Node::X => x,
        Node::Neg(a) => -eval(a, x),
        Node::Call(f, a) => {
            let v = eval(a, x);
            match f {
                Func::Sin => v.sin(),
                Func::Cos => v.cos(),
                Func::Tan => v.tan(),
                Func::Asin => v.asin(),
                Func::Acos => v.acos(),
                Func::Atan => v.atan(),
                Func::Sinh => v.sinh(),
                Func::Cosh => v.cosh(),
                Func::Tanh => v.tanh(),
                Func::Sqrt => v.sqrt(),
                Func::Cbrt => v.cbrt(),
                Func::Abs => v.abs(),
                Func::Ln => v.ln(),
                Func::Log => v.log10(),
                Func::Exp => v.exp(),
                Func::Floor => v.floor(),
                Func::Ceil => v.ceil(),
            }
        }
        Node::Op(op, a, b) => {
            let (a, b) = (eval(a, x), eval(b, x));
            match op {
                '+' => a + b,
                '-' => a - b,
                '*' => a * b,
                '/' => a / b,
                _ => real_power(a, b),
            }
        }
    }
}

/// Power with the real root of a negative base for exponents such as 1/3 or 2/5.
fn real_power(base: f64, exponent: f64) -> f64 {
    if base >= 0.0 || exponent.fract() == 0.0 {
        return base.powf(exponent);
    }
    for odd in [3.0, 5.0, 7.0, 9.0, 11.0] {
        let top = exponent * odd;
        if (top - top.round()).abs() < 1e-12 {
            let size = base.abs().powf(exponent);
            return if top.round() % 2.0 == 0.0 {
                size
            } else {
                -size
            };
        }
    }
    f64::NAN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_evaluate_like_a_student_writes_them() {
        for (text, x, want) in [
            ("x^2 - 4", 3.0, 5.0),
            ("-x^2", 3.0, -9.0),
            ("2x+1", 4.0, 9.0),
            ("y = 3(x-1)(x+2)", 2.0, 12.0),
            ("2^3^2", 0.0, 512.0),
            ("2^-1", 0.0, 0.5),
            ("x(x-1)/2", 5.0, 10.0),
            ("2sin(pi/2)x", 3.0, 6.0),
            ("xe^x", 1.0, std::f64::consts::E),
            ("log(1000) + ln(e)", 0.0, 4.0),
            ("x^(1/3)", -8.0, -2.0),
            ("8 - 3 - 2", 0.0, 3.0),
            ("x\u{b2} \u{2212} 2\u{b7}x", 5.0, 15.0),
            ("f(x) = sqrt(x)", 16.0, 4.0),
            ("arctan(1)*4", 0.0, std::f64::consts::PI),
            ("sin(x)", 0.5, 0.479_425_538_604_203),
            ("cos(x)", 0.5, 0.877_582_561_890_372_8),
            ("tan(x)", 0.5, 0.546_302_489_843_790_5),
            ("asin(x)", 0.25, 0.252_680_255_142_078_65),
            ("acos(x)", 0.25, 1.318_116_071_652_818),
            ("sinh(x)", 0.5, 0.521_095_305_493_747_4),
            ("cosh(x)", 0.5, 1.127_625_965_206_380_7),
            ("tanh(x)", 0.5, 0.462_117_157_260_009_8),
            ("2pi", 0.0, std::f64::consts::TAU),
            ("3e^x - 1", 0.0, 2.0),
            ("2*e-3", 0.0, 2.0 * std::f64::consts::E - 3.0),
            ("cbrt(x)", -27.0, -3.0),
            ("abs(x)", -2.5, 2.5),
            ("exp(x)", 0.5, 1.648_721_270_700_128),
            ("floor(x)", -2.5, -3.0),
            ("ceil(x)", -2.5, -2.0),
        ] {
            let got = Expr::parse(text).expect(text).eval(x);
            assert!((got - want).abs() < 1e-9, "{text} gave {got}");
        }
        assert!(Expr::parse("sqrt(x)").unwrap().eval(-1.0).is_nan());
        assert!(Expr::parse("x^0.5").unwrap().eval(-1.0).is_nan());
    }

    #[test]
    fn unclear_or_hostile_formulas_are_refused() {
        for text in [
            "",
            "1/2x",
            "x +",
            "(x",
            "x)",
            "sin x",
            "1 2",
            "2e-3x",
            "2e5",
            "x2",
            "x; rm",
            "import os",
            "|x|",
            "2,5x",
            "1.2.3",
            "foo(x)",
            "x y",
        ] {
            assert!(Expr::parse(text).is_err(), "{text}");
        }
        assert!(Expr::parse(&"(".repeat(150)).is_err());
        assert!(Expr::parse(&"-".repeat(150)).is_err());
        assert!(Expr::parse(&"x+".repeat(300)).is_err());
    }
}
