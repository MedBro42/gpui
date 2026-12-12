use std::fmt;
#[cfg(not(target_family = "wasm"))]
use std::{
    io,
    path::{Path, PathBuf},
};

#[cfg(not(target_family = "wasm"))]
use anyhow::Context as _;
use serde::{Deserialize, Serialize};

/// Largest amount a single transaction may hold: one billion dollars.
const MAX_AMOUNT: Cents = Cents(100_000_000_000);

/// A whole number of cents, so sums never pick up floating-point rounding errors.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Cents(pub i64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmountError {
    Empty,
    NotANumber,
    TooManyDecimals,
    Zero,
    TooLarge,
}

impl fmt::Display for AmountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AmountError::Empty => "Enter an amount.",
            AmountError::NotANumber => "Amounts look like 12 or 12.50.",
            AmountError::TooManyDecimals => "Use at most two digits after the decimal point.",
            AmountError::Zero => "The amount must be more than zero.",
            AmountError::TooLarge => "That amount is too large.",
        })
    }
}

impl Cents {
    /// Parses what a person types into an amount field: `12`, `12.5`, `$1,234.56`.
    pub fn parse(input: &str) -> Result<Cents, AmountError> {
        let trimmed = input.trim();
        let trimmed = trimmed.strip_prefix('$').unwrap_or(trimmed).trim_start();
        let cleaned: String = trimmed.chars().filter(|c| *c != ',').collect();
        if cleaned.is_empty() {
            return Err(AmountError::Empty);
        }

        let (whole, fraction) = match cleaned.split_once('.') {
            Some((whole, fraction)) => (whole, fraction),
            None => (cleaned.as_str(), ""),
        };
        let all_digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
        if (whole.is_empty() && fraction.is_empty()) || !all_digits(whole) || !all_digits(fraction)
        {
            return Err(AmountError::NotANumber);
        }
        if fraction.len() > 2 {
            return Err(AmountError::TooManyDecimals);
        }

        let mut cents: i64 = 0;
        for digit in whole.bytes() {
            cents = cents
                .checked_mul(10)
                .and_then(|c| c.checked_add(i64::from(digit - b'0')))
                .ok_or(AmountError::TooLarge)?;
        }
        let fraction_cents = match fraction.as_bytes() {
            [] => 0,
            [tens] => i64::from(tens - b'0') * 10,
            [tens, ones] => i64::from(tens - b'0') * 10 + i64::from(ones - b'0'),
            _ => unreachable!("fraction length checked above"),
        };
        let cents = cents
            .checked_mul(100)
            .and_then(|c| c.checked_add(fraction_cents))
            .ok_or(AmountError::TooLarge)?;

        match Cents(cents) {
            Cents(0) => Err(AmountError::Zero),
            amount if amount > MAX_AMOUNT => Err(AmountError::TooLarge),
            amount => Ok(amount),
        }
    }

    fn saturating_add(self, other: Cents) -> Cents {
        Cents(self.0.saturating_add(other.0))
    }

    fn saturating_sub(self, other: Cents) -> Cents {
        Cents(self.0.saturating_sub(other.0))
    }
}

impl fmt::Display for Cents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let magnitude = self.0.unsigned_abs();
        let dollars = (magnitude / 100).to_string();
        let mut grouped = String::with_capacity(dollars.len() + dollars.len() / 3);
        for (i, digit) in dollars.chars().enumerate() {
            if i > 0 && (dollars.len() - i).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(digit);
        }
        write!(f, "{sign}${grouped}.{:02}", magnitude % 100)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Category {
    Food,
    Housing,
    Transport,
    School,
    Fun,
    Other,
}

impl Category {
    pub const ALL: [Category; 6] = [
        Category::Food,
        Category::Housing,
        Category::Transport,
        Category::School,
        Category::Fun,
        Category::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Food => "Food",
            Category::Housing => "Housing",
            Category::Transport => "Transport",
            Category::School => "School",
            Category::Fun => "Fun",
            Category::Other => "Other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Income,
    Expense(Category),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TransactionId(u64);

impl TransactionId {
    pub fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transaction {
    pub id: TransactionId,
    pub description: String,
    pub amount: Cents,
    pub kind: Kind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    transactions: Vec<Transaction>,
}

impl Ledger {
    pub fn add(
        &mut self,
        description: impl Into<String>,
        amount: Cents,
        kind: Kind,
    ) -> TransactionId {
        let id = TransactionId(
            self.transactions
                .iter()
                .map(|transaction| transaction.id.0 + 1)
                .max()
                .unwrap_or(0),
        );
        self.transactions.push(Transaction {
            id,
            description: description.into(),
            amount,
            kind,
        });
        id
    }

    pub fn remove(&mut self, id: TransactionId) -> Option<Transaction> {
        let index = self.transactions.iter().position(|t| t.id == id)?;
        Some(self.transactions.remove(index))
    }

    /// Transactions in the order they were added.
    pub fn transactions(&self) -> &[Transaction] {
        &self.transactions
    }

    pub fn total_income(&self) -> Cents {
        self.transactions
            .iter()
            .filter(|t| t.kind == Kind::Income)
            .fold(Cents(0), |sum, t| sum.saturating_add(t.amount))
    }

    pub fn total_expenses(&self) -> Cents {
        self.transactions
            .iter()
            .filter(|t| matches!(t.kind, Kind::Expense(_)))
            .fold(Cents(0), |sum, t| sum.saturating_add(t.amount))
    }

    pub fn balance(&self) -> Cents {
        self.total_income().saturating_sub(self.total_expenses())
    }

    /// Spending per category, largest first, leaving out categories with no spending.
    pub fn spending_by_category(&self) -> Vec<(Category, Cents)> {
        let mut totals: Vec<(Category, Cents)> = Category::ALL
            .iter()
            .map(|&category| {
                let total = self
                    .transactions
                    .iter()
                    .filter(|t| t.kind == Kind::Expense(category))
                    .fold(Cents(0), |sum, t| sum.saturating_add(t.amount));
                (category, total)
            })
            .filter(|(_, total)| *total > Cents(0))
            .collect();
        totals.sort_by_key(|&(_, total)| std::cmp::Reverse(total));
        totals
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> serde_json::Result<Ledger> {
        serde_json::from_str(json)
    }

    /// Reads a ledger from disk. A missing file is an empty ledger, not an error.
    #[cfg(not(target_family = "wasm"))]
    pub fn load(path: &Path) -> anyhow::Result<Ledger> {
        match std::fs::read_to_string(path) {
            Ok(json) => Ledger::from_json(&json)
                .with_context(|| format!("{} is not a valid budget file", path.display())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Ledger::default()),
            Err(error) => Err(error).with_context(|| format!("could not read {}", path.display())),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn default_data_path() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("budget_tracker").join("ledger.json"))
}

/// Writes through a temporary file so a crash mid-write never leaves a half-written ledger.
#[cfg(not(target_family = "wasm"))]
pub fn write_atomically(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, contents)?;
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_amounts_people_type() {
        assert_eq!(Cents::parse("12"), Ok(Cents(1200)));
        assert_eq!(Cents::parse("12.5"), Ok(Cents(1250)));
        assert_eq!(Cents::parse("12.05"), Ok(Cents(1205)));
        assert_eq!(Cents::parse(" $1,234.56 "), Ok(Cents(123456)));
        assert_eq!(Cents::parse(".99"), Ok(Cents(99)));
        assert_eq!(Cents::parse("7."), Ok(Cents(700)));
    }

    #[test]
    fn rejects_bad_amounts() {
        assert_eq!(Cents::parse(""), Err(AmountError::Empty));
        assert_eq!(Cents::parse("$"), Err(AmountError::Empty));
        assert_eq!(Cents::parse("."), Err(AmountError::NotANumber));
        assert_eq!(Cents::parse("-5"), Err(AmountError::NotANumber));
        assert_eq!(Cents::parse("1.2.3"), Err(AmountError::NotANumber));
        assert_eq!(Cents::parse("ten"), Err(AmountError::NotANumber));
        assert_eq!(Cents::parse("1.234"), Err(AmountError::TooManyDecimals));
        assert_eq!(Cents::parse("0.00"), Err(AmountError::Zero));
        assert_eq!(Cents::parse("1000000000.01"), Err(AmountError::TooLarge));
        assert_eq!(
            Cents::parse("99999999999999999999"),
            Err(AmountError::TooLarge)
        );
    }

    #[test]
    fn formats_dollars_with_separators() {
        assert_eq!(Cents(0).to_string(), "$0.00");
        assert_eq!(Cents(5).to_string(), "$0.05");
        assert_eq!(Cents(123456).to_string(), "$1,234.56");
        assert_eq!(Cents(100_000_000).to_string(), "$1,000,000.00");
        assert_eq!(Cents(-2050).to_string(), "-$20.50");
        assert_eq!(Cents(i64::MIN).to_string(), "-$92,233,720,368,547,758.08");
    }

    #[test]
    fn totals_and_balance() {
        let mut ledger = Ledger::default();
        ledger.add("Paycheck", Cents(50_000), Kind::Income);
        ledger.add("Groceries", Cents(6_000), Kind::Expense(Category::Food));
        ledger.add("Pizza", Cents(2_000), Kind::Expense(Category::Food));
        ledger.add("Textbook", Cents(9_000), Kind::Expense(Category::School));

        assert_eq!(ledger.total_income(), Cents(50_000));
        assert_eq!(ledger.total_expenses(), Cents(17_000));
        assert_eq!(ledger.balance(), Cents(33_000));
        assert_eq!(
            ledger.spending_by_category(),
            vec![
                (Category::School, Cents(9_000)),
                (Category::Food, Cents(8_000))
            ]
        );
    }

    #[test]
    fn ids_stay_unique_after_removal() {
        let mut ledger = Ledger::default();
        let first = ledger.add("A", Cents(1), Kind::Income);
        let second = ledger.add("B", Cents(1), Kind::Income);
        assert_eq!(
            ledger.remove(second).map(|t| t.description),
            Some("B".into())
        );
        assert_eq!(ledger.remove(second), None);
        let third = ledger.add("C", Cents(1), Kind::Income);
        assert_ne!(third, first);
        assert_eq!(ledger.transactions().len(), 2);
    }

    #[test]
    fn round_trips_through_json() {
        let mut ledger = Ledger::default();
        ledger.add("Bus pass", Cents(4_500), Kind::Expense(Category::Transport));
        ledger.add("Birthday money", Cents(2_500), Kind::Income);
        let json = ledger.to_json().unwrap();
        assert_eq!(Ledger::from_json(&json).unwrap(), ledger);
    }

    #[test]
    fn missing_file_loads_as_empty_and_saved_file_loads_back() {
        let directory =
            std::env::temp_dir().join(format!("budget_tracker_test_{}", std::process::id()));
        let path = directory.join("nested").join("ledger.json");
        assert_eq!(Ledger::load(&path).unwrap(), Ledger::default());

        let mut ledger = Ledger::default();
        ledger.add("Rent", Cents(80_000), Kind::Expense(Category::Housing));
        write_atomically(&path, &ledger.to_json().unwrap()).unwrap();
        assert_eq!(Ledger::load(&path).unwrap(), ledger);

        std::fs::write(&path, "not json").unwrap();
        assert!(Ledger::load(&path).is_err());

        std::fs::remove_dir_all(&directory).unwrap();
    }
}
