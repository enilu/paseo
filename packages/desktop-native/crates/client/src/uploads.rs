//! Generic file attachments. Files dropped into the composer are uploaded via
//! the daemon's binary file-transfer channel (`file.upload.request` plus
//! FileBegin/FileChunk/FileEnd frames), then referenced from the message's
//! `attachments` array as `uploaded_file`.
use anyhow::{Context, Result, bail};
use paseo_native_protocol::{Value, json};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const MAX_UPLOAD_BYTES: usize = 100 * 1024 * 1024;
const CHUNK_SIZE: usize = 128 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UploadedAttachment {
    pub id: String,
    #[serde(rename = "fileName")]
    pub file_name: String,
    #[serde(rename = "mimeType")]
    pub mime_type: String,
    pub size: u64,
    #[serde(default)]
    pub path: String,
}

impl UploadedAttachment {
    pub fn to_wire(&self) -> Value {
        json!({
            "type": "uploaded_file",
            "id": self.id,
            "fileName": self.file_name,
            "mimeType": self.mime_type,
            "size": self.size,
            "path": self.path,
        })
    }
}

pub fn encode_file_frame(opcode: u8, request_id: &str, body: &[u8]) -> Vec<u8> {
    let id = request_id.as_bytes();
    let mut frame = Vec::with_capacity(2 + id.len() + body.len());
    frame.push(opcode);
    frame.push(id.len() as u8);
    frame.extend_from_slice(id);
    frame.extend_from_slice(body);
    frame
}

pub fn file_begin_frame(request_id: &str, metadata: &Value) -> Result<Vec<u8>> {
    let metadata = serde_json::to_vec(metadata).context("FileBegin metadata")?;
    if metadata.len() > 0xffff {
        bail!("FileBegin 元数据过长");
    }
    let mut body = Vec::with_capacity(2 + metadata.len());
    body.push((metadata.len() >> 8) as u8);
    body.push(metadata.len() as u8);
    body.extend_from_slice(&metadata);
    Ok(encode_file_frame(0x10, request_id, &body))
}

pub fn file_chunk_frame(request_id: &str, chunk: &[u8]) -> Vec<u8> {
    encode_file_frame(0x11, request_id, chunk)
}

pub fn file_end_frame(request_id: &str) -> Vec<u8> {
    encode_file_frame(0x12, request_id, &[])
}

pub fn file_upload_request(
    file_name: &str,
    mime_type: &str,
    size: u64,
    modified_at: &str,
    request_id: &str,
) -> Value {
    json!({
        "type": "file.upload.request",
        "fileName": file_name,
        "mimeType": mime_type,
        "size": size,
        "modifiedAt": modified_at,
        "requestId": request_id,
    })
}

pub fn uploaded_file_from_response(response: &Value) -> Result<UploadedAttachment> {
    let file = &response["payload"]["file"];
    if file["type"] != "uploaded_file" {
        let error = response["payload"]["error"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("上传被主机拒绝");
        bail!("{error}");
    }
    Ok(UploadedAttachment {
        id: text_or(file, "id").to_string(),
        file_name: text_or(file, "fileName").to_string(),
        mime_type: text_or(file, "mimeType").to_string(),
        size: file["size"].as_u64().unwrap_or(0),
        path: text_or(file, "path").to_string(),
    })
}

fn text_or<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

pub fn guess_mime(file_name: &str) -> String {
    let extension = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" | "jpe" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" | "md" | "log" | "csv" | "json" | "rs" | "ts" | "tsx" | "js" | "py" | "toml"
        | "yaml" | "yml" | "xml" | "html" | "css" | "sh" | "bat" | "ps1" | "sql" | "ini" => {
            "text/plain"
        }
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "zip" => "application/zip",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "gz" => "application/gzip",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        _ => "application/octet-stream",
    }
    .to_string()
}

/// Reads the file (bounded) and streams it to the host through the binary
/// file-transfer channel. Returns the uploaded_file attachment on success.
pub async fn upload_file_bytes(
    rpc: &crate::transport::Rpc,
    file_name: &str,
    bytes: Vec<u8>,
    modified_at: &str,
) -> Result<UploadedAttachment> {
    if bytes.len() > MAX_UPLOAD_BYTES {
        bail!("单个附件不能超过 100 MB");
    }
    let mime_type = guess_mime(file_name);
    let upload_id = uuid::Uuid::new_v4().to_string();
    let request_id = format!("upl-{upload_id}");
    let size = bytes.len() as u64;

    let request = file_upload_request(file_name, &mime_type, size, modified_at, &request_id);
    let pending = rpc.request_no_queue(request);

    let begin = file_begin_frame(
        &request_id,
        &json!({"mime": mime_type, "size": size, "encoding": "binary", "modifiedAt": modified_at, "fileName": file_name}),
    )?;
    rpc.send_binary(&begin).await?;
    for chunk in bytes.chunks(CHUNK_SIZE) {
        rpc.send_binary(&file_chunk_frame(&request_id, chunk))
            .await?;
    }
    rpc.send_binary(&file_end_frame(&request_id)).await?;

    let response = pending.await.context("上传被中断")??;
    uploaded_file_from_response(&response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_frames_match_wire_format() {
        let begin = file_begin_frame(
            "req-1",
            &json!({"mime":"text/plain","size":3,"encoding":"binary","modifiedAt":"2026-01-01","fileName":"a.txt"}),
        )
        .unwrap();
        assert_eq!(begin[0], 0x10);
        assert_eq!(begin[1] as usize, "req-1".len());
        let meta_len =
            ((begin[2 + "req-1".len()] as usize) << 8) | begin[3 + "req-1".len()] as usize;
        assert!(meta_len > 0);
        assert_eq!(begin.len(), 2 + "req-1".len() + 2 + meta_len);

        let chunk = file_chunk_frame("req-1", &[1, 2, 3]);
        assert_eq!(chunk[0], 0x11);
        assert_eq!(&chunk[2..2 + "req-1".len()], b"req-1");
        assert_eq!(&chunk[2 + "req-1".len()..], &[1, 2, 3]);

        let end = file_end_frame("req-1");
        assert_eq!(end[0], 0x12);
        assert_eq!(end.len(), 2 + "req-1".len());
    }

    #[test]
    fn uploaded_file_response_maps_and_rejects_errors() {
        let ok = uploaded_file_from_response(&json!({
            "payload": {"file": {"type": "uploaded_file", "id": "f1", "fileName": "doc.pdf", "mimeType": "application/pdf", "size": 9, "path": "/tmp/f1"}}
        }))
        .unwrap();
        assert_eq!(ok.id, "f1");
        assert_eq!(ok.to_wire()["type"], "uploaded_file");

        let failed = uploaded_file_from_response(&json!({"payload": {"error": "quota"}}));
        assert!(failed.is_err());
        assert!(failed.unwrap_err().to_string().contains("quota"));
    }

    #[test]
    fn mime_guess_covers_common_types() {
        assert_eq!(guess_mime("a.PNG"), "image/png");
        assert_eq!(guess_mime("b.pdf"), "application/pdf");
        assert_eq!(guess_mime("c.unknown"), "application/octet-stream");
        assert_eq!(guess_mime("d.md"), "text/plain");
    }
}
