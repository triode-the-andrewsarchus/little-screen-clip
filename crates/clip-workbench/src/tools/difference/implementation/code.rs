use super::Design;

impl Design {
    pub(super) fn list(&self) -> String {
        let values: Vec<_> = if self.bits == 0 {
            self.coeffs.iter().map(|v| format!("{v:.17e}")).collect()
        } else {
            self.quantized().iter().map(ToString::to_string).collect()
        };
        values
            .chunks(if self.fir { 4 } else { 5 })
            .map(|v| v.join(", "))
            .collect::<Vec<_>>()
            .join(",\n    ")
    }
    pub(super) fn source(&self, rust: bool) -> String {
        let count = self.coeffs.len();
        let states = if self.fir { count } else { count / 5 * 4 };
        let layout = if self.fir {
            "FIR, newest tap first"
        } else {
            "Direct form I, b0 b1 b2 a1 a2, subtract feedback"
        };
        let head = format!("// {layout}. Zero the {states} state samples once per channel.\n");
        let list = self.list();
        if rust {
            let (sample, wide) = match self.bits {
                15 => ("i16", "i64"),
                31 => ("i32", "i128"),
                _ => ("f64", "f64"),
            };
            let convert = if self.bits == 0 {
                "    x".into()
            } else {
                format!(
                    "    // Q{} coefficients scaled by 2^-{}\n    const D: Acc = {};\n    let y = x.signum() * ((x.abs() + D / 2) / D);\n    y.clamp(Sample::MIN as Acc, Sample::MAX as Acc) as Sample",
                    self.bits,
                    self.shift,
                    self.divisor()
                )
            };
            let binding = if self.fir { "" } else { "mut " };
            let body = if self.fir { RUST_FIR } else { RUST_IIR };
            format!(
                "{head}pub type Sample = {sample};\ntype Acc = {wide};\nconst C: [Acc; {count}] = [\n    {list}\n];\nfn output(x: Acc) -> Sample {{\n{convert}\n}}\npub fn filter({binding}x: Sample, s: &mut [Sample; {states}]) -> Sample {{\n{body}\n}}\n"
            )
        } else {
            let (sample, wide) = match self.bits {
                15 => ("int16_t", "int64_t"),
                31 => ("int32_t", "__int128"),
                _ => ("double", "double"),
            };
            let convert = if self.bits == 0 {
                "    return x;".into()
            } else {
                let width = self.bits + 1;
                format!(
                    "    // Q{} coefficients scaled by 2^-{}\n    const acc_t d = {}LL;\n    acc_t y = (x < 0 ? x - d/2 : x + d/2) / d;\n    if (y < INT{width}_MIN) return INT{width}_MIN;\n    if (y > INT{width}_MAX) return INT{width}_MAX;\n    return (sample_t)y;",
                    self.bits,
                    self.shift,
                    self.divisor()
                )
            };
            let body = if self.fir { C_FIR } else { C_IIR };
            format!(
                "{head}#include <stdint.h>\ntypedef {sample} sample_t;\ntypedef {wide} acc_t;\nenum {{ N = {count} }};\nstatic const acc_t c[N] = {{\n    {list}\n}};\nstatic sample_t output(acc_t x) {{\n{convert}\n}}\nsample_t filter(sample_t x, sample_t s[{states}]) {{\n{body}\n}}\n"
            )
        }
    }
}
const RUST_FIR: &str = r#"    s.rotate_right(1);
    s[0] = x;
    output(C.iter().zip(s).map(|(&a, v)| a * *v as Acc).sum())"#;
const RUST_IIR: &str = r#"    for (b, z) in C.chunks_exact(5).zip(s.chunks_exact_mut(4)) {
        let y = output(b[0]*x as Acc + b[1]*z[0] as Acc + b[2]*z[1] as Acc
                     - b[3]*z[2] as Acc - b[4]*z[3] as Acc);
        z.copy_from_slice(&[x, z[0], y, z[2]]);
        x = y;
    }
    x"#;
const C_FIR: &str = r#"    for (int i = N-1; i > 0; --i) s[i] = s[i-1];
    s[0] = x;
    acc_t y = 0;
    for (int i = 0; i < N; ++i) y += c[i]*s[i];
    return output(y);"#;
const C_IIR: &str = r#"    for (int i = 0; i < N; i += 5, s += 4) {
        const acc_t *b = c+i;
        sample_t y = output(b[0]*x + b[1]*s[0] + b[2]*s[1]
                          - b[3]*s[2] - b[4]*s[3]);
        s[1] = s[0]; s[0] = x;
        s[3] = s[2]; s[2] = y;
        x = y;
    }
    return x;"#;
