// small random number generator that starts from a seed, the same seed always gives the same numbers.
pub struct Rng(u64);

impl Rng {
    // starts the generator from a seed.
    pub fn new(seed: u64) -> Self {
        // the seed is the whole state.
        Self(seed)
    }

    // the next 64 random bits, using the splitmix64 steps.
    pub fn next_u64(&mut self) -> u64 {
        // move the state forward by a fixed odd number.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        // mix the bits of the state so nearby states give unrelated numbers.
        let mut z = self.0;
        // first mixing round.
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        // second mixing round.
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        // final shift gives the result.
        z ^ (z >> 31)
    }

    // a number from 0 up to but not including 1.
    pub fn unit(&mut self) -> f64 {
        // the top 53 bits fit exactly into the precision of an f64.
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    // a number from low up to but not including high.
    pub fn float(&mut self, low: f64, high: f64) -> f64 {
        // stretch the unit number to the range.
        low + self.unit() * (high - low)
    }

    // a whole number from low up to but not including high.
    pub fn range(&mut self, low: i64, high: i64) -> i64 {
        // the remainder of a random number keeps it inside the range, the tiny bias does not matter here.
        low + (self.next_u64() % (high - low) as u64) as i64
    }

    // true with the given chance, 0.4 means 4 times in 10.
    pub fn chance(&mut self, p: f64) -> bool {
        // compare a unit number with the chance.
        self.unit() < p
    }

    // one item of a list that is not empty.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        // a random position inside the list.
        &items[self.range(0, items.len() as i64) as usize]
    }
}