//! 自动更新端到端集成测试（本地模拟 Release 服务器，不访问外网）：
//! 真实生成 minisign 密钥对并签名安装包，验证 cargo-packager-updater 的下载与验签安全机制。

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use base64::Engine;
use snap_ana::updater::{check_for_update, download_verified_update_bytes};

fn handle_conn(mut stream: TcpStream, manifest_json: &str, package_bytes: &[u8]) {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
    stream.set_write_timeout(Some(Duration::from_secs(5))).ok();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
        }
    }
    if buf.is_empty() {
        return;
    }
    let req = String::from_utf8_lossy(&buf);
    let first_line = req.lines().next().unwrap_or("");
    let path = first_line.split_whitespace().nth(1).unwrap_or("/");
    if path.contains("latest.json") {
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            manifest_json.len(),
            manifest_json
        );
        let _ = stream.write_all(resp.as_bytes());
    } else {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            package_bytes.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(package_bytes);
    }
    let _ = stream.flush();
}

#[test]
fn full_updater_signature_verification_pipeline() {
    // 1. 生成测试用密钥对（模拟 cargo-packager 在 CI 中签名的行为）
    let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
    let pk_box = kp.pk.to_box().unwrap().to_string();
    let pubkey_b64 = base64::engine::general_purpose::STANDARD.encode(pk_box.as_bytes());

    // 伪造的安装包内容
    let real_pkg = b"FAKE NSIS SETUP INSTALLER BYTES v0.6.0".to_vec();
    let sig_box = minisign::sign(
        Some(&kp.pk),
        &kp.sk,
        &real_pkg[..],
        Some("timestamp:1"),
        Some("test"),
    )
    .unwrap();
    let sig_b64 = base64::engine::general_purpose::STANDARD.encode(sig_box.to_string().as_bytes());

    // 2. 场景 A：正确签名 + 更高版本 -> 检查检出更新，下载验签通过且字节一致
    {
        // 先绑定端口以构造完整下载 URL
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let manifest = serde_json::json!({
            "version": "0.6.0",
            "notes": "新版本测试",
            "pub_date": "2026-12-25T00:00:00Z",
            "platforms": {
                "windows-x86_64": {
                    "signature": sig_b64,
                    "url": "",
                    "format": "nsis"
                }
            }
        });
        let mut manifest_obj: serde_json::Value =
            serde_json::from_str(&manifest.to_string()).unwrap();
        manifest_obj["platforms"]["windows-x86_64"]["url"] =
            serde_json::Value::String(format!("http://{addr}/pkg.exe"));
        let manifest_str = manifest_obj.to_string();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_t = Arc::clone(&stop);
        let pkg_clone = real_pkg.clone();
        let h = thread::spawn(move || {
            while !stop_t.load(std::sync::atomic::Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => handle_conn(stream, &manifest_str, &pkg_clone),
                    _ => thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        let ep = format!("http://{addr}/latest.json");

        let info = check_for_update(&ep, &pubkey_b64, "0.5.0")
            .unwrap()
            .expect("should find update 0.6.0");
        assert_eq!(info.version, "0.6.0");

        let progress_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let pc_clone = std::sync::Arc::clone(&progress_calls);
        let bytes =
            download_verified_update_bytes(&ep, &pubkey_b64, "0.5.0", "0.6.0", move |_, _| {
                pc_clone.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            });
        assert!(
            bytes.is_ok(),
            "valid signature download must succeed: {:?}",
            bytes.err()
        );
        assert_eq!(bytes.unwrap(), real_pkg);
        assert!(progress_calls.load(std::sync::atomic::Ordering::Relaxed) > 0);

        // 当前版本 >= 0.6.0 时不应提示更新
        assert!(check_for_update(&ep, &pubkey_b64, "0.6.0")
            .unwrap()
            .is_none());

        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = h.join();
    }

    // 3. 场景 B：安装包被篡改一个字节（签名不变） -> 验签必须拒绝！
    {
        let tampered_pkg = {
            let mut p = real_pkg.clone();
            p[0] ^= 0xFF;
            p
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let manifest = serde_json::json!({
            "version": "0.6.1",
            "platforms": { "windows-x86_64": { "signature": sig_b64, "url": format!("http://{addr}/pkg.exe"), "format": "nsis" } }
        }).to_string();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_t = Arc::clone(&stop);
        let h = thread::spawn(move || {
            while !stop_t.load(std::sync::atomic::Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => handle_conn(stream, &manifest, &tampered_pkg),
                    _ => thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        let ep = format!("http://{addr}/latest.json");
        let res = download_verified_update_bytes(&ep, &pubkey_b64, "0.5.0", "0.6.1", |_, _| {});
        assert!(
            res.is_err(),
            "tampered package MUST fail signature verification and never install"
        );
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = h.join();
    }
}
