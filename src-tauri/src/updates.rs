//! Fail-closed update manifest checking for Task 12.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize)]
pub struct UpdateManifest { pub version: String, pub protocol_version: i64, pub download_url: Option<String>, pub sha256: Option<String>, pub signature: Option<String> }

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct UpdateCheck { pub available: bool, pub compatible: bool, pub version: Option<String>, pub protocol_version: Option<i64>, pub message: String, pub install_performed: bool }

fn version(value: &str) -> Option<(u64,u64,u64)> {
    let mut parts=value.trim().trim_start_matches('v').split('.').map(|p| p.parse::<u64>().ok());
    Some((parts.next()??,parts.next()??,parts.next().unwrap_or(Some(0))?))
}

pub fn check_manifest(current_version: &str, current_protocol: i64, json: &str) -> Result<UpdateCheck, String> {
    let manifest:UpdateManifest=serde_json::from_str(json).map_err(|_| "Manifest cập nhật không hợp lệ.".to_string())?;
    let current=version(current_version).ok_or_else(|| "Phiên bản hiện tại không hợp lệ.".to_string())?;
    let offered=version(&manifest.version).ok_or_else(|| "Phiên bản trong manifest không hợp lệ.".to_string())?;
    let available=offered>current;
    let compatible=manifest.protocol_version==current_protocol || manifest.protocol_version==current_protocol-1;
    let message=if !available { "WISE đang ở phiên bản mới nhất hoặc manifest không mới hơn." }
        else if !compatible { "Bản cập nhật cần tương thích giao thức đồng bộ; hãy cập nhật theo kế hoạch của chủ dự án." }
        else if manifest.signature.is_none() { "Có bản cập nhật tương thích, nhưng chưa có chữ ký phát hành; không tự cài đặt." }
        else { "Có bản cập nhật tương thích; người dùng phải xác nhận cài đặt sau khi kiểm tra chữ ký và checksum." };
    Ok(UpdateCheck { available, compatible, version:Some(manifest.version), protocol_version:Some(manifest.protocol_version), message:message.to_string(), install_performed:false })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn compatible_new_manifest_is_reported_without_installing() { let result=check_manifest("0.1.0",1,r#"{"version":"0.2.0","protocol_version":1,"download_url":"https://updates.invalid/wise","sha256":"fake"}"#).unwrap(); assert!(result.available&&result.compatible&&!result.install_performed); assert!(result.message.contains("không tự cài đặt")); }
    #[test] fn newer_protocol_is_not_compatible() { let result=check_manifest("0.1.0",1,r#"{"version":"0.2.0","protocol_version":3}"#).unwrap(); assert!(result.available&&!result.compatible); }
}
