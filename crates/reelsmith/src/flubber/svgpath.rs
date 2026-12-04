//! Port of svgpath 2.2.1's path parser + `abs()` + `toString()` (MIT, fontello),
//! reduced to what flubber's svg.js uses.

use super::svg::js_num;

#[derive(Debug, Clone, PartialEq)]
pub struct Seg {
    pub cmd: char,
    pub params: Vec<f64>,
}

impl Seg {
    fn new(cmd: char, params: Vec<f64>) -> Seg {
        Seg { cmd, params }
    }
}

fn param_count(cmd_lc: char) -> usize {
    match cmd_lc {
        'a' => 7,
        'c' => 6,
        'h' => 1,
        'l' | 'm' => 2,
        'q' | 's' => 4,
        't' => 2,
        'v' => 1,
        'z' => 0,
        'r' => 4,
        _ => 0,
    }
}

fn is_space(ch: u32) -> bool {
    matches!(ch, 0x0A | 0x0D | 0x2028 | 0x2029 | 0x20 | 0x09 | 0x0B | 0x0C | 0xA0)
        || (ch >= 0x1680
            && matches!(
                ch,
                0x1680 | 0x180E | 0x2000..=0x200A | 0x202F | 0x205F | 0x3000 | 0xFEFF
            ))
}

fn is_command(code: u32) -> bool {
    matches!(code | 0x20, 0x6D | 0x7A | 0x6C | 0x68 | 0x76 | 0x63 | 0x73 | 0x71 | 0x74 | 0x61 | 0x72)
}

fn is_digit(code: u32) -> bool {
    (48..=57).contains(&code)
}

fn is_digit_start(code: u32) -> bool {
    is_digit(code) || code == 0x2B || code == 0x2D || code == 0x2E
}

struct State<'a> {
    index: usize,
    chars: Vec<char>,
    max: usize,
    result: Vec<Seg>,
    param: f64,
    err: String,
    segment_start: usize,
    data: Vec<f64>,
    _path: &'a str,
}

impl<'a> State<'a> {
    fn code_at(&self, i: usize) -> u32 {
        if i < self.max { self.chars[i] as u32 } else { 0 }
    }
    fn skip_spaces(&mut self) {
        while self.index < self.max && is_space(self.code_at(self.index)) {
            self.index += 1;
        }
    }
    fn scan_flag(&mut self) {
        let c = self.code_at(self.index);
        if c == 0x30 {
            self.param = 0.0;
            self.index += 1;
            return;
        }
        if c == 0x31 {
            self.param = 1.0;
            self.index += 1;
            return;
        }
        self.err = format!("SvgPath: arc flag can be 0 or 1 only (at pos {})", self.index);
    }
    fn scan_param(&mut self) {
        let start = self.index;
        let max = self.max;
        let mut index = start;
        let mut has_ceiling = false;
        let mut has_decimal = false;
        let mut has_dot = false;

        if index >= max {
            self.err = format!("SvgPath: missed param (at pos {index})");
            return;
        }
        let mut ch = self.code_at(index);

        if ch == 0x2B || ch == 0x2D {
            index += 1;
            ch = if index < max { self.code_at(index) } else { 0 };
        }

        if !is_digit(ch) && ch != 0x2E {
            self.err = format!("SvgPath: param should start with 0..9 or `.` (at pos {index})");
            return;
        }

        if ch != 0x2E {
            let zero_first = ch == 0x30;
            index += 1;
            ch = if index < max { self.code_at(index) } else { 0 };
            if zero_first && index < max && ch != 0 && is_digit(ch) {
                self.err = format!("SvgPath: numbers started with `0` such as `09` are illegal (at pos {start})");
                return;
            }
            while index < max && is_digit(self.code_at(index)) {
                index += 1;
                has_ceiling = true;
            }
            ch = if index < max { self.code_at(index) } else { 0 };
        }

        if ch == 0x2E {
            has_dot = true;
            index += 1;
            while index < max && is_digit(self.code_at(index)) {
                index += 1;
                has_decimal = true;
            }
            ch = if index < max { self.code_at(index) } else { 0 };
        }

        if ch == 0x65 || ch == 0x45 {
            if has_dot && !has_ceiling && !has_decimal {
                self.err = format!("SvgPath: invalid float exponent (at pos {index})");
                return;
            }
            index += 1;
            ch = if index < max { self.code_at(index) } else { 0 };
            if ch == 0x2B || ch == 0x2D {
                index += 1;
            }
            if index < max && is_digit(self.code_at(index)) {
                while index < max && is_digit(self.code_at(index)) {
                    index += 1;
                }
            } else {
                self.err = format!("SvgPath: invalid float exponent (at pos {index})");
                return;
            }
        }

        self.index = index;
        let text: String = self.chars[start..index].iter().collect();
        self.param = text.parse::<f64>().unwrap_or(f64::NAN) + 0.0;
    }
    fn finalize_segment(&mut self) {
        let mut cmd = self.chars[self.segment_start];
        let mut cmd_lc = cmd.to_ascii_lowercase();
        let mut params = std::mem::take(&mut self.data);

        if cmd_lc == 'm' && params.len() > 2 {
            self.result.push(Seg::new(cmd, vec![params[0], params[1]]));
            params = params[2..].to_vec();
            cmd_lc = 'l';
            cmd = if cmd == 'm' { 'l' } else { 'L' };
        }

        if cmd_lc == 'r' {
            self.result.push(Seg::new(cmd, params));
        } else {
            let n = param_count(cmd_lc);
            let mut rest = &params[..];
            while rest.len() >= n {
                self.result.push(Seg::new(cmd, rest[..n].to_vec()));
                rest = &rest[n..];
                if n == 0 {
                    break;
                }
            }
        }
    }
    fn scan_segment(&mut self) {
        let max = self.max;
        self.segment_start = self.index;
        let cmd_code = self.code_at(self.index);
        let is_arc = (cmd_code | 0x20) == 0x61;

        if !is_command(cmd_code) {
            self.err = format!("SvgPath: bad command {} (at pos {})", self.chars[self.index], self.index);
            return;
        }

        let need_params = param_count((cmd_code as u8 as char).to_ascii_lowercase());
        self.index += 1;
        self.skip_spaces();
        self.data = Vec::new();

        if need_params == 0 {
            self.finalize_segment();
            return;
        }

        let mut comma_found = false;
        loop {
            for i in (1..=need_params).rev() {
                if is_arc && (i == 3 || i == 4) {
                    self.scan_flag();
                } else {
                    self.scan_param();
                }
                if !self.err.is_empty() {
                    self.finalize_segment();
                    return;
                }
                self.data.push(self.param);
                self.skip_spaces();
                comma_found = false;
                if self.index < max && self.code_at(self.index) == 0x2C {
                    self.index += 1;
                    self.skip_spaces();
                    comma_found = true;
                }
            }
            if comma_found {
                continue;
            }
            if self.index >= max {
                break;
            }
            if !is_digit_start(self.code_at(self.index)) {
                break;
            }
        }
        self.finalize_segment();
    }
}

/// svgpath pathParse: segments or an error message.
pub fn path_parse(path: &str) -> Result<Vec<Seg>, String> {
    let mut state = State {
        index: 0,
        chars: path.chars().collect(),
        max: path.chars().count(),
        result: Vec::new(),
        param: 0.0,
        err: String::new(),
        segment_start: 0,
        data: Vec::new(),
        _path: path,
    };
    let max = state.max;
    state.skip_spaces();
    while state.index < max && state.err.is_empty() {
        state.scan_segment();
    }
    if !state.result.is_empty() {
        let c0 = state.result[0].cmd;
        if c0 != 'm' && c0 != 'M' {
            state.err = "SvgPath: string should start with `M` or `m`".into();
        }
    }
    if !state.err.is_empty() {
        return Err(state.err);
    }
    Ok(state.result)
}

/// svgpath .abs(): relative commands to absolute, in place.
pub fn abs(segments: &mut Vec<Seg>) {
    let mut last_x = 0.0;
    let mut last_y = 0.0;
    let mut contour_start_x = 0.0;
    let mut contour_start_y = 0.0;

    for s in segments.iter_mut() {
        let name = s.cmd;
        let name_uc = name.to_ascii_uppercase();
        let is_relative = name != name_uc;
        if is_relative {
            s.cmd = name_uc;
            match name {
                'v' => s.params[0] += last_y,
                'a' => {
                    s.params[5] += last_x;
                    s.params[6] += last_y;
                }
                _ => {
                    for i in 0..s.params.len() {
                        if i % 2 == 0 {
                            s.params[i] += last_x;
                        } else {
                            s.params[i] += last_y;
                        }
                    }
                }
            }
        }
        // update current point from the (now absolute) segment
        match s.cmd {
            'M' => {
                last_x = s.params[0];
                last_y = s.params[1];
                contour_start_x = last_x;
                contour_start_y = last_y;
            }
            'H' => last_x = s.params[0],
            'V' => last_y = s.params[0],
            'Z' => {
                last_x = contour_start_x;
                last_y = contour_start_y;
            }
            _ => {
                last_x = s.params[s.params.len() - 2];
                last_y = s.params[s.params.len() - 1];
            }
        }
    }
}

/// svgpath .toString(): compact serialization (space before non-negative params,
/// command letter only when it changes, "z m" keeps its space).
pub fn to_string(segments: &[Seg]) -> String {
    let mut result = String::new();
    let mut prev_cmd = '\0';
    for segment in segments {
        let cmd = segment.cmd;
        let mut cmd_skipped = false;
        if cmd != prev_cmd || cmd == 'm' || cmd == 'M' {
            if cmd == 'm' && prev_cmd == 'z' {
                result.push(' ');
            }
            result.push(cmd);
            cmd_skipped = false;
        } else {
            cmd_skipped = true;
        }
        for (pos, val) in segment.params.iter().enumerate() {
            if pos == 0 {
                if cmd_skipped && *val >= 0.0 {
                    result.push(' ');
                }
            } else if *val >= 0.0 {
                result.push(' ');
            }
            result.push_str(&js_num(*val));
        }
        prev_cmd = cmd;
    }
    result
}
