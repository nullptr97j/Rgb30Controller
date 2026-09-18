pub const BITS: usize = 8;

pub unsafe trait BitRepr:
    bytemuck::Pod + bytemuck::Zeroable + num_traits::PrimInt {
    type Bytes: bytemuck::Pod + bytemuck::Zeroable + AsRef<[u8]> + AsMut<[u8]>;

    const BIT_SIZE: usize = std::mem::size_of::<Self>() * BITS;
    const ONE: Self;
    const ZERO: Self;

    fn to_bytes(self: Self) -> Self::Bytes;
    fn from_bytes(bytes: Self::Bytes) -> Self;
}

macro_rules! impl_bit_repr {
    ($i: ident) => {
        unsafe impl BitRepr for $i {
            type Bytes = [u8; std::mem::size_of::<$i>()];
            const ONE: Self = 1;
            const ZERO: Self = 0;

            #[inline]
            fn to_bytes(self: Self) -> Self::Bytes {
                Self::to_le_bytes(self)
            }

            #[inline]
            fn from_bytes(bytes: Self::Bytes) -> Self {
                Self::from_le_bytes(bytes)
            }
        }
    };
}

impl_bit_repr!(u8);
impl_bit_repr!(i8);
impl_bit_repr!(u16);
impl_bit_repr!(i16);
impl_bit_repr!(u32);
impl_bit_repr!(i32);
impl_bit_repr!(u64);
impl_bit_repr!(i64);
impl_bit_repr!(usize);
impl_bit_repr!(isize);
impl_bit_repr!(u128);
impl_bit_repr!(i128);

#[repr(transparent)]
    #[derive(Default, Clone, Copy, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PackedBitset<B: BitRepr>(B::Bytes);

pub struct MutBorrowedBit<'a> {
    byte: &'a mut u8,
    mask: u8
}

impl MutBorrowedBit<'_> {
    pub const fn get(&self) -> bool {
        *self.byte & self.mask != 0
    }

    pub const fn set(&mut self, x: bool) {
        let val = if x {
            *self.byte | self.mask
        } else {
            *self.byte & !self.mask
        };
        *self.byte = val;
    }
}

impl<B: BitRepr> PackedBitset<B> {
    pub const fn new() -> Self {
        Self(
            bytemuck::zeroed()
        )
    }

    #[inline]
    pub fn set(&mut self, i: usize, x: bool) {
        assert!(
            i < B::BIT_SIZE,
            "index out of bounds: {:?} >= {:?}",
            i,
            B::BIT_SIZE
        );
        let w = i / BITS;
        let b = i % BITS;
        let flag = 1 << b;

        let byte = unsafe {
            self.0.as_mut().get_unchecked_mut(w)
        };
        let val = if x {
            *byte | flag
        } else {
            *byte & !flag
        };
        *byte = val;
    }

    #[inline]
    pub const fn from_bytes(bytes: B::Bytes) -> Self {
        Self(bytes)
    }

    #[inline]
    pub fn from_raw(raw: B) -> Self {
        Self(raw.to_bytes())
    }

    #[inline]
    pub fn into_raw(self) -> B {
        B::from_bytes(self.0)
    }

    #[inline]
    pub fn get(&self, i: usize) -> Option<bool> {
        if i >= B::BIT_SIZE {
            return None;
        }
        let w = i / BITS;
        let b = i % BITS;
        self.0.as_ref()
            .get(w)
            .map(|&block| (block & (1 << b)) != 0)
    }

    #[inline]
    pub fn get_mut(&mut self, i: usize) -> Option<MutBorrowedBit<'_>> {
        if i >= B::BIT_SIZE {
            return None;
        }
        let w = i / BITS;
        let b = i % BITS;
        self.0.as_mut()
            .get_mut(w)
            .map(|byte| MutBorrowedBit { byte, mask: 1 << b as u8 })
    }

    pub fn is_all_clear(&self) -> bool {
        B::from_bytes(self.0) == B::ZERO
    }

    #[inline]
    pub fn diff(self, other: Self) -> Self {
        Self(
            (B::from_bytes(self.0) ^ B::from_bytes(other.0)).to_bytes()
        )
    }

    #[inline]
    pub unsafe fn get_unchecked(&self, i: usize) -> bool {
        let w = i / BITS;
        let b = i % BITS;

        let byte = self.0.as_ref().get_unchecked(w);
        byte & (1 << b) != 0
    }

    // Iterator over set bits
    pub fn iter_set(&self) -> impl Iterator<Item = usize> + '_ {
        (0..B::BIT_SIZE).filter(move |&i| unsafe { self.get_unchecked(i) })
    }
    
    // Iterator over all bits with their values
    pub fn iter(&self) -> impl Iterator<Item = (usize, bool)> + '_ {
        (0..B::BIT_SIZE).map(move |i| (i, unsafe { self.get_unchecked(i) }))
    }


    // Check if a specific key is pressed
    pub fn contains(&self, idx: usize) -> bool {
        self.get(idx).unwrap_or(false)
    }

    // Check if any of the D-pad keys changed
    pub fn contains_any(&self, mask: Self) -> bool {
        (self.into_raw() & mask.into_raw()) != B::ZERO
    }

    /// # Safety
    /// This is safe because:
    /// - Each `MutBorrowedBit` borrows a disjoint bit within a byte
    /// - Multiple mutable references to the same byte are to different bits
    /// - No two `MutBorrowedBit`s can mutate the same bit
    /// - Bytes are correctly partitioned (8 bits per byte)
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (usize, MutBorrowedBit<'_>)> {
        let ptr = self.0.as_mut().as_mut_ptr();
        (0..B::BIT_SIZE).map(move |i| {
            (i, MutBorrowedBit {
                byte: unsafe { &mut *ptr.add(i / BITS) },
                mask: 1 << (i % BITS),
            })
        })
    }
}