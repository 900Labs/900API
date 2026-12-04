use rquickjs::allocator::{Allocator, RustAllocator};
use std::cell::Cell;
use std::ptr;
use std::rc::Rc;

const ALLOCATION_OVERHEAD: usize = 16;

pub(super) struct BoundedAllocator {
    limit: usize,
    used: usize,
    pub(super) exhausted: Rc<Cell<bool>>,
}

impl BoundedAllocator {
    pub(super) fn new(limit: usize, exhausted: Rc<Cell<bool>>) -> Self {
        Self {
            limit,
            used: 0,
            exhausted,
        }
    }

    fn charge(size: usize) -> Option<usize> {
        size.checked_next_multiple_of(align_of::<u64>())?
            .checked_add(ALLOCATION_OVERHEAD)
    }

    fn fits(&self, charge: Option<usize>) -> bool {
        let fits = charge.is_some_and(|charge| charge <= self.limit - self.used);
        if !fits {
            self.exhausted.set(true);
        }
        fits
    }

    fn finish_allocation(&mut self, ptr: *mut u8) -> *mut u8 {
        if ptr.is_null() {
            self.exhausted.set(true);
        } else {
            // SAFETY: The just-allocated pointer came from RustAllocator and is live.
            self.used += Self::charge(unsafe { RustAllocator::usable_size(ptr) })
                .expect("the charged allocation fits");
        }
        ptr
    }
}

// SAFETY: All pointers and layouts come from rquickjs's RustAllocator. We only
// account for sizes and delegate memory operations back to that same allocator.
unsafe impl Allocator for BoundedAllocator {
    fn alloc(&mut self, size: usize) -> *mut u8 {
        if !self.fits(Self::charge(size)) {
            return ptr::null_mut();
        }
        self.finish_allocation(RustAllocator.alloc(size))
    }

    fn calloc(&mut self, count: usize, size: usize) -> *mut u8 {
        if !self.fits(count.checked_mul(size).and_then(Self::charge)) {
            return ptr::null_mut();
        }
        self.finish_allocation(RustAllocator.calloc(count, size))
    }

    unsafe fn dealloc(&mut self, ptr: *mut u8) {
        // SAFETY: The allocator contract guarantees that ptr is one of our live allocations.
        let size = unsafe { RustAllocator::usable_size(ptr) };
        self.used -= Self::charge(size).expect("the live allocation was charged");
        unsafe { RustAllocator.dealloc(ptr) };
    }

    unsafe fn realloc(&mut self, ptr: *mut u8, size: usize) -> *mut u8 {
        if ptr.is_null() {
            return self.alloc(size);
        }
        if size == 0 {
            // SAFETY: The non-null pointer is live and was allocated by this allocator.
            unsafe { self.dealloc(ptr) };
            return ptr::null_mut();
        }
        // SAFETY: Same as dealloc. realloc failure leaves the old allocation live.
        let old_size = unsafe { RustAllocator::usable_size(ptr) };
        if !self.fits(Self::charge(size)) {
            // Allow room for both buffers when realloc moves the allocation.
            return ptr::null_mut();
        }
        let new_ptr = unsafe { RustAllocator.realloc(ptr, size) };
        if !new_ptr.is_null() {
            self.used -= Self::charge(old_size).expect("the live allocation was charged");
        }
        self.finish_allocation(new_ptr)
    }

    unsafe fn usable_size(ptr: *mut u8) -> usize {
        // SAFETY: The allocator contract guarantees that ptr is one of our live allocations.
        unsafe { RustAllocator::usable_size(ptr) }
    }
}
