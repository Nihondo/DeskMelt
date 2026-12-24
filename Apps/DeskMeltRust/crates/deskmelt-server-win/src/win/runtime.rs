//! Thread-bound Windows Runtime initialization for capture and its workers.

use std::marker::PhantomData;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::core::Result;

/// Must be dropped on the initializing thread, after its WinRT/COM objects.
pub(crate) struct Mta(PhantomData<*mut ()>);

impl Mta {
    pub(crate) fn new() -> Result<Self> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        Ok(Self(PhantomData))
    }
}

impl Drop for Mta {
    fn drop(&mut self) {
        unsafe {
            RoUninitialize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::CO_E_NOTINITIALIZED;
    use windows::Win32::System::Com::{
        APTTYPE, APTTYPE_MTA, APTTYPEQUALIFIER, APTTYPEQUALIFIER_IMPLICIT_MTA, APTTYPEQUALIFIER_NONE,
        CoGetApartmentType,
    };

    fn apartment() -> Result<(APTTYPE, APTTYPEQUALIFIER)> {
        let mut kind = APTTYPE::default();
        let mut qualifier = APTTYPEQUALIFIER::default();
        unsafe {
            CoGetApartmentType(&mut kind, &mut qualifier)?;
        }
        Ok((kind, qualifier))
    }

    #[test]
    fn native_hevc_runtime_pairs_nested_mta_lifetimes() {
        std::thread::spawn(|| {
            {
                let _first = Mta::new().unwrap();
                {
                    let _second = Mta::new().unwrap();
                }
                assert_eq!(apartment().unwrap(), (APTTYPE_MTA, APTTYPEQUALIFIER_NONE));
            }
            match apartment() {
                Ok((kind, qualifier)) => {
                    assert_eq!(kind, APTTYPE_MTA);
                    assert_eq!(qualifier, APTTYPEQUALIFIER_IMPLICIT_MTA);
                }
                Err(error) => assert_eq!(error.code(), CO_E_NOTINITIALIZED),
            }
        })
        .join()
        .unwrap();
    }
}
