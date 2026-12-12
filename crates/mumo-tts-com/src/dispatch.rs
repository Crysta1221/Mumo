use std::mem::{ManuallyDrop, size_of};

use windows::{
    Win32::{
        Foundation::{SysAllocStringLen, VARIANT_BOOL},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CLSIDFromString, COINIT_APARTMENTTHREADED, CoCreateInstance,
                CoInitializeEx, CoUninitialize, DISPATCH_FLAGS, DISPATCH_METHOD,
                DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPATCH_PROPERTYPUTREF, DISPPARAMS,
                IDispatch,
            },
            Ole::{
                DISPID_PROPERTYPUT, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound,
            },
            Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW},
            Variant::{
                VAR_CHANGE_FLAGS, VARENUM, VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0,
                VT_ARRAY, VT_BOOL, VT_BSTR, VT_DISPATCH, VT_I4, VT_UNKNOWN, VariantChangeType,
                VariantClear,
            },
        },
    },
    core::{BSTR, GUID, Interface, PCWSTR},
};

pub struct Apartment;

impl Apartment {
    pub fn enter() -> Result<Self, String> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() }.map_err(|error| {
            format!(
                "Windows 音声連携を初期化できませんでした（{}）。",
                error.code()
            )
        })?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

pub struct Dispatch(IDispatch);

impl Dispatch {
    pub fn new(prog_id: &str, product: &str) -> Result<Self, String> {
        // Read the registration directly. CLSIDFromProgID can create a registry entry for an unknown ProgID.
        let subkey: Vec<u16> = format!("{prog_id}\\CLSID")
            .encode_utf16()
            .chain([0])
            .collect();
        let mut clsid = [0u16; 40];
        let mut bytes = size_of::<[u16; 40]>() as u32;
        unsafe {
            RegGetValueW(
                HKEY_CLASSES_ROOT,
                PCWSTR(subkey.as_ptr()),
                PCWSTR::null(),
                RRF_RT_REG_SZ,
                None,
                Some(clsid.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
            .ok()
        }
        .map_err(|_| format!("{product} の COM コンポーネントが見つかりません。インストール状態とビット数を確認してください。"))?;
        let id = unsafe { CLSIDFromString(PCWSTR(clsid.as_ptr())) }
            .map_err(|_| format!("{product} の COM 登録を読み取れません。"))?;
        let dispatch = unsafe { CoCreateInstance(&id, None, CLSCTX_INPROC_SERVER) }
            .map_err(|error| format!("{product} に接続できませんでした（{}）。", error.code()))?;
        Ok(Self(dispatch))
    }

    pub fn get(&self, name: &str) -> Result<Value, String> {
        self.invoke(name, DISPATCH_PROPERTYGET, vec![])
    }

    pub fn call(&self, name: &str, args: Vec<Value>) -> Result<Value, String> {
        self.invoke(name, DISPATCH_METHOD | DISPATCH_PROPERTYGET, args)
    }

    pub fn set(&self, name: &str, value: Value) -> Result<(), String> {
        let flags = if value.inner().vt == VT_DISPATCH {
            DISPATCH_PROPERTYPUTREF
        } else {
            DISPATCH_PROPERTYPUT
        };
        self.invoke(name, flags, vec![value]).map(drop)
    }

    fn invoke(
        &self,
        name: &str,
        flags: DISPATCH_FLAGS,
        mut args: Vec<Value>,
    ) -> Result<Value, String> {
        let fail = |error: windows::core::Error| {
            format!("音声エンジンの {name} に失敗しました（{}）。", error.code())
        };
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut dispid = 0;
        let iid = GUID::zeroed();
        unsafe {
            self.0
                .GetIDsOfNames(&iid, &PCWSTR(wide.as_ptr()), 1, 0, &mut dispid)
        }
        .map_err(fail)?;
        // IDispatch expects positional arguments in reverse order.
        args.reverse();
        let mut assigned = DISPID_PROPERTYPUT;
        let mut params = DISPPARAMS::default();
        if !args.is_empty() {
            params.rgvarg = args.as_mut_ptr().cast();
            params.cArgs = args.len() as u32;
        }
        if flags == DISPATCH_PROPERTYPUT || flags == DISPATCH_PROPERTYPUTREF {
            params.rgdispidNamedArgs = &mut assigned;
            params.cNamedArgs = 1;
        }
        let mut result = Value(VARIANT::default());
        unsafe {
            self.0.Invoke(
                dispid,
                &iid,
                0,
                flags,
                &params,
                Some(&mut result.0),
                None,
                None,
            )
        }
        .map_err(fail)?;
        Ok(result)
    }
}

#[repr(transparent)]
pub struct Value(VARIANT);

impl Value {
    fn new(vt: VARENUM, data: VARIANT_0_0_0) -> Self {
        Self(VARIANT {
            Anonymous: VARIANT_0 {
                Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                    vt,
                    Anonymous: data,
                    ..Default::default()
                }),
            },
        })
    }

    fn inner(&self) -> &VARIANT_0_0 {
        // The types used by these interfaces have the standard VARIANT header, never DECIMAL.
        unsafe { &self.0.Anonymous.Anonymous }
    }

    pub fn text(value: &str) -> Result<Self, String> {
        let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
        // A null BSTR reaches .NET as null. Preserve an empty editor draft as an empty string.
        let raw = unsafe { SysAllocStringLen(Some(&wide[..wide.len() - 1])) }.into_raw();
        if raw.is_null() {
            return Err("音声エンジンに渡すテキストを確保できませんでした。".into());
        }
        Ok(Self::new(
            VT_BSTR,
            VARIANT_0_0_0 {
                bstrVal: ManuallyDrop::new(unsafe { BSTR::from_raw(raw) }),
            },
        ))
    }

    fn convert(&self, expected: VARENUM) -> Result<Self, String> {
        let mut result = Self(VARIANT::default());
        unsafe { VariantChangeType(&mut result.0, &self.0, VAR_CHANGE_FLAGS(0), expected) }
            .map_err(|_| "音声エンジンが予期しない形式の値を返しました。".to_owned())?;
        Ok(result)
    }

    pub fn int(&self) -> Result<i32, String> {
        if self.inner().vt == VT_I4 {
            return Ok(unsafe { self.inner().Anonymous.lVal });
        }
        let converted = self.convert(VT_I4)?;
        Ok(unsafe { converted.inner().Anonymous.lVal })
    }

    pub fn string(&self) -> Result<String, String> {
        if self.inner().vt == VT_BSTR {
            return Ok(unsafe { self.inner().Anonymous.bstrVal.to_string() });
        }
        let converted = self.convert(VT_BSTR)?;
        Ok(unsafe { converted.inner().Anonymous.bstrVal.to_string() })
    }

    pub fn string_array(&self) -> Result<Vec<String>, String> {
        if self.inner().vt != (VT_ARRAY | VT_BSTR) {
            return Err("音声エンジンが予期しない形式の話者一覧を返しました。".into());
        }
        let values = unsafe { self.inner().Anonymous.parray };
        if values.is_null() {
            return Ok(Vec::new());
        }
        let error = |_| "音声エンジンの話者一覧を読み取れませんでした。".to_owned();
        let start = unsafe { SafeArrayGetLBound(values, 1) }.map_err(error)?;
        let end = unsafe { SafeArrayGetUBound(values, 1) }.map_err(error)?;
        (start..=end)
            .map(|index| {
                let mut name = BSTR::new();
                unsafe { SafeArrayGetElement(values, &index, (&mut name as *mut BSTR).cast()) }
                    .map_err(error)?;
                Ok(name.to_string())
            })
            .collect()
    }

    pub fn dispatch(&self) -> Result<Dispatch, String> {
        let result = match self.inner().vt {
            VT_DISPATCH => unsafe { (*self.inner().Anonymous.pdispVal).clone() },
            VT_UNKNOWN => unsafe { self.inner().Anonymous.punkVal.as_ref() }
                .and_then(|unknown| unknown.cast().ok()),
            _ => None,
        };
        result
            .map(Dispatch)
            .ok_or_else(|| "音声エンジンが予期しない形式の値を返しました。".into())
    }
}

impl Drop for Value {
    fn drop(&mut self) {
        let _ = unsafe { VariantClear(&mut self.0) };
    }
}

impl From<i32> for Value {
    fn from(value: i32) -> Self {
        Self::new(VT_I4, VARIANT_0_0_0 { lVal: value })
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::new(
            VT_BOOL,
            VARIANT_0_0_0 {
                boolVal: VARIANT_BOOL::from(value),
            },
        )
    }
}

impl From<&Dispatch> for Value {
    fn from(value: &Dispatch) -> Self {
        Self::new(
            VT_DISPATCH,
            VARIANT_0_0_0 {
                pdispVal: ManuallyDrop::new(Some(value.0.clone())),
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_draft_is_an_allocated_zero_length_bstr() {
        let value = Value::text("").unwrap();
        assert_eq!(value.inner().vt, VT_BSTR);

        // BSTR is transparent over its pointer. Dereferencing it returns an empty slice
        // for both a null and a zero-length BSTR, so check the raw pointer separately.
        let bstr = unsafe { &*value.inner().Anonymous.bstrVal };
        let raw = unsafe { std::ptr::from_ref(bstr).cast::<*const u16>().read() };
        assert!(!raw.is_null());
        assert!(bstr.is_empty());
        assert_eq!(value.string().unwrap(), "");
    }
}
