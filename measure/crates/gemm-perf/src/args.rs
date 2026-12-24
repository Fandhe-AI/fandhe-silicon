//! `--name value` の並びを読む。既定値は持たず、呼び出し側が必須の欠けを決める。

use crate::error::ToolError;

/// 読んだ引数。出てきた順を保つ。
pub(crate) struct Args<'a> {
    values: Vec<(&'a str, &'a str)>,
}

impl<'a> Args<'a> {
    /// `known` に無い名・値の欠け・`repeatable` に無い名の重複は `Usage`。
    pub(crate) fn parse(
        args: &[&'a str],
        known: &[&str],
        repeatable: &[&str],
    ) -> Result<Self, ToolError> {
        let mut values: Vec<(&'a str, &'a str)> = Vec::new();
        let mut it = args.iter();
        while let Some(&name) = it.next() {
            if !known.contains(&name) {
                return Err(ToolError::Usage("unknown argument"));
            }
            let &value = it.next().ok_or(ToolError::Usage("missing value"))?;
            if !repeatable.contains(&name) && values.iter().any(|(n, _)| *n == name) {
                return Err(ToolError::Usage("duplicate argument"));
            }
            values.push((name, value));
        }
        Ok(Self { values })
    }

    /// 必須の値。
    pub(crate) fn required(&self, name: &str) -> Result<&'a str, ToolError> {
        self.values
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| *v)
            .ok_or(ToolError::Usage("missing required argument"))
    }

    /// 繰り返せる名の値。0 件も受ける。
    pub(crate) fn all(&self, name: &str) -> Vec<&'a str> {
        self.values
            .iter()
            .filter(|(n, _)| *n == name)
            .map(|(_, v)| *v)
            .collect()
    }

    /// 繰り返せる名の値。1 つも無ければ `Usage`。
    pub(crate) fn required_all(&self, name: &str) -> Result<Vec<&'a str>, ToolError> {
        let all = self.all(name);
        if all.is_empty() {
            return Err(ToolError::Usage("missing required argument"));
        }
        Ok(all)
    }
}

/// ASCII の数字だけの整数。符号・空白・先頭の 0（`"0"` だけは可）・桁あふれは `Usage`。
pub(crate) fn number<T: TryFrom<u64>>(text: &str) -> Result<T, ToolError> {
    const BAD: ToolError = ToolError::Usage("invalid number");
    let bytes = text.as_bytes();
    if bytes.is_empty()
        || !bytes.iter().all(u8::is_ascii_digit)
        || (bytes.len() > 1 && bytes[0] == b'0')
    {
        return Err(BAD);
    }
    let value: u64 = text.parse().map_err(|_| BAD)?;
    T::try_from(value).map_err(|_| BAD)
}
