use csv::StringRecord;

const MAX_DEPTH: usize = 32;

pub(super) fn display(record: &StringRecord, row: u32, col: usize) -> Option<String> {
    record.get(col)?.strip_prefix('=')?;
    Some(number(record, row, col).map_or_else(str::to_owned, |n| n.to_string()))
}

pub(super) fn number(record: &StringRecord, row: u32, col: usize) -> Result<f64, &'static str> {
    cell(record, row, col, &mut Vec::new(), &mut 2000)
}

fn cell(
    record: &StringRecord,
    row: u32,
    col: usize,
    visited: &mut Vec<usize>,
    fuel: &mut u32,
) -> Result<f64, &'static str> {
    let raw = record.get(col).ok_or("#REF!")?.trim();
    let result = if let Some(source) = raw.strip_prefix('=') {
        if visited.contains(&col) {
            return Err("#CYCLE!");
        }
        if source.len() > 512 || visited.len() >= MAX_DEPTH {
            return Err("#LIMIT!");
        }
        visited.push(col);
        let mut parser = Parser {
            input: source.as_bytes(),
            row,
            record,
            visited,
            fuel,
        };
        let value = parser.expression(0);
        let end = parser.peek().is_none();
        visited.pop();
        if !end {
            return value.and(Err("#FORMULA!"));
        }
        value?
    } else {
        raw.parse().map_err(|_| "#VALUE!")?
    };
    result.is_finite().then_some(result).ok_or("#VALUE!")
}

struct Parser<'a> {
    input: &'a [u8],
    row: u32,
    record: &'a StringRecord,
    visited: &'a mut Vec<usize>,
    fuel: &'a mut u32,
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<u8> {
        while self.input.first().is_some_and(u8::is_ascii_whitespace) {
            self.input = &self.input[1..];
        }
        self.input.first().copied()
    }

    fn take(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.input = &self.input[1..];
            true
        } else {
            false
        }
    }

    fn expression(&mut self, depth: usize) -> Result<f64, &'static str> {
        let mut out = self.term(depth)?;
        loop {
            if self.take(b'+') {
                out += self.term(depth)?;
            } else if self.take(b'-') {
                out -= self.term(depth)?;
            } else {
                return Ok(out);
            }
        }
    }

    fn term(&mut self, depth: usize) -> Result<f64, &'static str> {
        let mut out = self.factor(depth)?;
        loop {
            if self.take(b'*') {
                out *= self.factor(depth)?;
            } else if self.take(b'/') {
                let right = self.factor(depth)?;
                if right == 0.0 {
                    return Err("#DIV/0!");
                }
                out /= right;
            } else {
                return Ok(out);
            }
        }
    }

    fn factor(&mut self, depth: usize) -> Result<f64, &'static str> {
        if depth > MAX_DEPTH || *self.fuel == 0 {
            return Err("#LIMIT!");
        }
        *self.fuel -= 1;
        if self.take(b'-') {
            return self.factor(depth + 1).map(|n| -n);
        }
        if self.take(b'+') {
            return self.factor(depth + 1);
        }
        if self.take(b'(') {
            let result = self.expression(depth + 1)?;
            return self.take(b')').then_some(result).ok_or("#FORMULA!");
        }
        if self.peek().is_some_and(|b| b.is_ascii_alphabetic()) {
            let name = self.word();
            if self.take(b'(') {
                return self.aggregate(name, depth + 1);
            }
            let column = self.reference(name)?;
            return cell(self.record, self.row, column, self.visited, self.fuel);
        }
        let len = self
            .input
            .iter()
            .take_while(|b| b.is_ascii_digit() || **b == b'.')
            .count();
        let raw = std::str::from_utf8(&self.input[..len]).map_err(|_| "#FORMULA!")?;
        self.input = &self.input[len..];
        raw.parse().map_err(|_| "#FORMULA!")
    }

    fn word(&mut self) -> String {
        self.peek();
        let len = self
            .input
            .iter()
            .take_while(|b| b.is_ascii_alphabetic())
            .count();
        let chars = self.input[..len]
            .iter()
            .map(|b| b.to_ascii_uppercase() as char)
            .collect();
        self.input = &self.input[len..];
        chars
    }

    fn reference(&mut self, name: String) -> Result<usize, &'static str> {
        let len = self.input.iter().take_while(|b| b.is_ascii_digit()).count();
        let row: u32 = std::str::from_utf8(&self.input[..len])
            .map_err(|_| "#REF!")?
            .parse()
            .map_err(|_| "#REF!")?;
        self.input = &self.input[len..];
        if row != self.row + 2 || name.is_empty() || name.len() > 3 {
            return Err("#REF!");
        }
        Ok(name
            .bytes()
            .fold(0, |col, b| col * 26 + usize::from(b - b'A' + 1))
            - 1)
    }

    fn aggregate(&mut self, name: String, depth: usize) -> Result<f64, &'static str> {
        if !matches!(name.as_str(), "SUM" | "AVERAGE" | "MIN" | "MAX") {
            return Err("#NAME?");
        }
        let mut sum = 0.0;
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        let mut count = 0_u32;
        let mut record = |value: f64| {
            sum += value;
            min = min.min(value);
            max = max.max(value);
            count += 1;
        };
        loop {
            let before = self.input;
            let word = self.word();
            let first = self.reference(word);
            if let Ok(first) = first
                && self.take(b':')
            {
                let word = self.word();
                let last = self.reference(word)?;
                if last < first || last >= self.record.len() {
                    return Err("#REF!");
                }
                for col in first..=last {
                    if *self.fuel == 0 {
                        return Err("#LIMIT!");
                    }
                    *self.fuel -= 1;
                    record(cell(self.record, self.row, col, self.visited, self.fuel)?);
                }
            } else {
                self.input = before;
                record(self.expression(depth)?);
            }
            if self.take(b')') {
                break;
            }
            if !self.take(b',') {
                return Err("#FORMULA!");
            }
        }
        Ok(match name.as_str() {
            "AVERAGE" => sum / f64::from(count),
            "MIN" => min,
            "MAX" => max,
            _ => sum,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_same_row_arithmetic_ranges_and_cycles() {
        let record = StringRecord::from(vec![
            "3",
            "7",
            "=A2 + B2 * 2",
            "=AVERAGE(A2:C2, 5)",
            "=E2",
            "=B3",
        ]);
        assert_eq!(number(&record, 0, 2), Ok(17.0));
        assert_eq!(number(&record, 0, 3), Ok(8.0));
        assert_eq!(number(&record, 0, 4), Err("#CYCLE!"));
        assert_eq!(number(&record, 0, 5), Err("#REF!"));
    }
}
