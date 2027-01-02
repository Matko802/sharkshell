pub struct Fft {
    n: usize,
    rev: Vec<usize>,
    cos: Vec<f64>,
    sin: Vec<f64>,
    re: Vec<f64>,
    im: Vec<f64>,
}

impl Fft {
    pub fn new(n: usize) -> Self {
        let n = n.max(1);
        let mut bits = 0usize;
        while (1usize << bits) < n {
            bits += 1;
        }
        let mut rev = vec![0usize; n];
        for i in 0..n {
            let mut x = i;
            let mut r = 0usize;
            for _ in 0..bits {
                r = (r << 1) | (x & 1);
                x >>= 1;
            }
            rev[i] = r;
        }
        let half = n / 2;
        let mut cos = vec![0.0; half];
        let mut sin = vec![0.0; half];
        for k in 0..half {
            let angle = 2.0 * std::f64::consts::PI * k as f64 / n as f64;
            cos[k] = angle.cos();
            sin[k] = angle.sin();
        }
        Fft {
            n,
            rev,
            cos,
            sin,
            re: vec![0.0; n],
            im: vec![0.0; n],
        }
    }

    pub fn process(&mut self, input: &[f64], out_mag: &mut [f64], max_bin: usize) {
        let n = self.n;
        for i in 0..n {
            let j = self.rev[i];
            self.re[j] = input[i];
            self.im[j] = 0.0;
        }
        let mut len = 2usize;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            let mut start = 0usize;
            while start < n {
                for j in 0..half {
                    let k = j * step;
                    let wr = self.cos[k];
                    let wi = -self.sin[k];
                    let a = start + j;
                    let b = a + half;
                    let ra = self.re[a];
                    let ia = self.im[a];
                    let rb = self.re[b];
                    let ib = self.im[b];
                    let tr = rb * wr - ib * wi;
                    let ti = rb * wi + ib * wr;
                    self.re[a] = ra + tr;
                    self.im[a] = ia + ti;
                    self.re[b] = ra - tr;
                    self.im[b] = ia - ti;
                }
                start += len;
            }
            len <<= 1;
        }
        let last = (max_bin + 1).min(out_mag.len());
        for k in 0..last {
            let re = self.re[k];
            let im = self.im[k];
            out_mag[k] = (re * re + im * im).sqrt();
        }
    }
}
