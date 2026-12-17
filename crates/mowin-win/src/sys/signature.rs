//! Authenticode 校验：先查文件内嵌签名，再查系统目录签名（catalog，System32 下大多数文件是这种）。

use super::wide;
use mowin_core::model::Signature;
use std::ffi::c_void;
use std::path::Path;
use windows::core::{GUID, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Security::Cryptography::Catalog::{
    CryptCATAdminAcquireContext2, CryptCATAdminCalcHashFromFileHandle2,
    CryptCATAdminEnumCatalogFromHash, CryptCATAdminReleaseCatalogContext,
    CryptCATAdminReleaseContext, CryptCATCatalogInfoFromContext, CATALOG_INFO,
};
use windows::Win32::Security::Cryptography::{CertGetNameStringW, CERT_NAME_SIMPLE_DISPLAY_TYPE};
use windows::Win32::Security::WinTrust::{
    WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData,
    WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_CATALOG_INFO, WINTRUST_DATA,
    WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CHOICE_CATALOG, WTD_CHOICE_FILE, WTD_REVOKE_NONE,
    WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_GENERIC_READ, FILE_SHARE_READ, OPEN_EXISTING,
};

const TRUST_E_NOSIGNATURE: i32 = 0x800B0100u32 as i32;
const TRUST_E_SUBJECT_FORM_UNKNOWN: i32 = 0x800B0003u32 as i32;
const TRUST_E_PROVIDER_UNKNOWN: i32 = 0x800B0001u32 as i32;

/// 校验并取得签名者名称。
pub fn verify(path: &Path) -> Signature {
    let p = path.to_string_lossy().to_string();
    if !path.exists() {
        return Signature::Unknown;
    }
    match verify_embedded(&p) {
        Ok(signer) => Signature::Valid { signer },
        Err(code)
            if code == TRUST_E_NOSIGNATURE
                || code == TRUST_E_SUBJECT_FORM_UNKNOWN
                || code == TRUST_E_PROVIDER_UNKNOWN =>
        {
            match verify_catalog(&p) {
                Some(Ok(signer)) => Signature::Valid { signer },
                Some(Err(code)) => Signature::Invalid {
                    reason: format!("catalog 0x{code:08X}"),
                },
                None => Signature::Unsigned,
            }
        }
        Err(code) => Signature::Invalid {
            reason: format!("0x{:08X}", code as u32),
        },
    }
}

unsafe fn run(data: &mut WINTRUST_DATA) -> (i32, Option<String>) {
    let mut action: GUID = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    data.dwStateAction = WTD_STATEACTION_VERIFY;
    let code = WinVerifyTrust(
        HWND(-1isize as *mut c_void),
        &mut action,
        data as *mut _ as *mut c_void,
    );
    let signer = if code == 0 {
        signer_name(data.hWVTStateData)
    } else {
        None
    };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    let _ = WinVerifyTrust(
        HWND(-1isize as *mut c_void),
        &mut action,
        data as *mut _ as *mut c_void,
    );
    (code, signer)
}

unsafe fn signer_name(state: HANDLE) -> Option<String> {
    let prov = WTHelperProvDataFromStateData(state);
    if prov.is_null() {
        return None;
    }
    let sgnr = WTHelperGetProvSignerFromChain(prov, 0, false, 0);
    if sgnr.is_null() {
        return None;
    }
    let cert = WTHelperGetProvCertFromChain(sgnr, 0);
    if cert.is_null() || (*cert).pCert.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 256];
    let n = CertGetNameStringW(
        (*cert).pCert,
        CERT_NAME_SIMPLE_DISPLAY_TYPE,
        0,
        None,
        Some(&mut buf),
    );
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
}

fn verify_embedded(path: &str) -> Result<String, i32> {
    let w = wide(path);
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(w.as_ptr()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        ..Default::default()
    };
    let (code, signer) = unsafe { run(&mut data) };
    if code == 0 {
        Ok(signer.unwrap_or_else(|| "(未知签名者)".into()))
    } else {
        Err(code)
    }
}

/// 在系统 catalog 中查找文件哈希。找不到返回 None。
fn verify_catalog(path: &str) -> Option<Result<String, u32>> {
    unsafe {
        let w = wide(path);
        let file = CreateFileW(
            PCWSTR(w.as_ptr()),
            FILE_GENERIC_READ.0,
            FILE_SHARE_READ,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
        .ok()?;
        let mut admin = 0isize;
        let sha256 = wide("SHA256");
        if CryptCATAdminAcquireContext2(&mut admin, None, PCWSTR(sha256.as_ptr()), None, None)
            .is_err()
        {
            let _ = CloseHandle(file);
            return None;
        }
        let mut size = 0u32;
        let _ = CryptCATAdminCalcHashFromFileHandle2(admin, file, &mut size, None, None);
        let mut hash = vec![0u8; size as usize];
        let ok = size > 0
            && CryptCATAdminCalcHashFromFileHandle2(
                admin,
                file,
                &mut size,
                Some(hash.as_mut_ptr()),
                None,
            )
            .is_ok();
        let _ = CloseHandle(file);
        if !ok {
            let _ = CryptCATAdminReleaseContext(admin, 0);
            return None;
        }
        let cat = CryptCATAdminEnumCatalogFromHash(admin, &hash, None, None);
        if cat == 0 {
            let _ = CryptCATAdminReleaseContext(admin, 0);
            return None;
        }
        let mut info = CATALOG_INFO {
            cbStruct: std::mem::size_of::<CATALOG_INFO>() as u32,
            ..Default::default()
        };
        let result = if CryptCATCatalogInfoFromContext(cat, &mut info, 0).is_ok() {
            let member_tag: Vec<u16> = hex::encode_upper(&hash)
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let mut ci = WINTRUST_CATALOG_INFO {
                cbStruct: std::mem::size_of::<WINTRUST_CATALOG_INFO>() as u32,
                pcwszCatalogFilePath: PCWSTR(info.wszCatalogFile.as_ptr()),
                pcwszMemberTag: PCWSTR(member_tag.as_ptr()),
                pcwszMemberFilePath: PCWSTR(w.as_ptr()),
                pbCalculatedFileHash: hash.as_mut_ptr(),
                cbCalculatedFileHash: hash.len() as u32,
                hCatAdmin: admin,
                ..Default::default()
            };
            let mut data = WINTRUST_DATA {
                cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
                dwUIChoice: WTD_UI_NONE,
                fdwRevocationChecks: WTD_REVOKE_NONE,
                dwUnionChoice: WTD_CHOICE_CATALOG,
                Anonymous: WINTRUST_DATA_0 { pCatalog: &mut ci },
                ..Default::default()
            };
            let (code, signer) = run(&mut data);
            Some(if code == 0 {
                Ok(signer.unwrap_or_else(|| "Microsoft Windows".into()))
            } else {
                Err(code as u32)
            })
        } else {
            None
        };
        let _ = CryptCATAdminReleaseCatalogContext(admin, cat, 0);
        let _ = CryptCATAdminReleaseContext(admin, 0);
        result
    }
}
