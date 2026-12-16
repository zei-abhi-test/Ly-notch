use std::ffi::c_void;
use std::sync::mpsc::Sender;
use std::thread;

use serde::Deserialize;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
    WINHTTP_FLAG_SECURE,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{w, HSTRING};

use crate::core::events::{PlatformEvent, WeatherData, WeatherIcon};
use crate::platform::window::WM_APP_WAKE;

const INTERNET_DEFAULT_HTTPS_PORT: u16 = 443;

#[derive(Deserialize)]
struct OpenMeteoCurrent {
    temperature_2m: f64,
    weather_code: i32,
}

#[derive(Deserialize)]
struct OpenMeteoResponse {
    current: Option<OpenMeteoCurrent>,
}

pub fn spawn_weather_fetch(
    hwnd: HWND,
    tx: Sender<PlatformEvent>,
    city: String,
    lat: f64,
    lon: f64,
    unit: String,
) {
    let hwnd_raw = hwnd.0 as usize;
    thread::Builder::new()
        .name("ly-notch-weather".to_string())
        .spawn(move || {
            let celsius = !unit.eq_ignore_ascii_case("fahrenheit");
            if let Some(body) = fetch_open_meteo_json(lat, lon, celsius) {
                if let Some(data) = parse_open_meteo_response(&body, &city, celsius) {
                    let _ = tx.send(PlatformEvent::WeatherUpdated(data));
                    unsafe {
                        let _ = PostMessageW(
                            HWND(hwnd_raw as *mut c_void),
                            WM_APP_WAKE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    return;
                }
            }
            let fallback = WeatherData {
                city,
                temp_display: "--°".to_string(),
                condition: "Offline".to_string(),
                icon: WeatherIcon::Cloudy,
                loaded: false,
            };
            let _ = tx.send(PlatformEvent::WeatherUpdated(fallback));
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_raw as *mut c_void),
                    WM_APP_WAKE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        })
        .ok();
}

fn fetch_open_meteo_json(lat: f64, lon: f64, celsius: bool) -> Option<String> {
    let unit_q = if celsius { "celsius" } else { "fahrenheit" };
    let path = HSTRING::from(format!(
        "/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,weather_code&temperature_unit={unit_q}"
    ));

    unsafe {
        let session = WinHttpOpen(
            w!("Ly-notch/1.0"),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            None,
            None,
            0,
        );
        if session.is_null() {
            return None;
        }
        let connect = WinHttpConnect(
            session,
            w!("api.open-meteo.com"),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        );
        if connect.is_null() {
            let _ = WinHttpCloseHandle(session);
            return None;
        }
        let request = WinHttpOpenRequest(
            connect,
            w!("GET"),
            &path,
            None,
            None,
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if request.is_null() {
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
            return None;
        }

        let mut bytes = Vec::new();
        if WinHttpSendRequest(request, None, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(request, std::ptr::null_mut()).is_ok()
        {
            loop {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(request, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let to_read = avail.min(16 * 1024);
                let mut chunk = vec![0u8; to_read as usize];
                let mut read: u32 = 0;
                if WinHttpReadData(
                    request,
                    chunk.as_mut_ptr() as *mut c_void,
                    to_read,
                    &mut read,
                )
                .is_err()
                    || read == 0
                {
                    break;
                }
                bytes.extend_from_slice(&chunk[..read as usize]);
                if bytes.len() > 64 * 1024 {
                    break;
                }
            }
        }

        let _ = WinHttpCloseHandle(request);
        let _ = WinHttpCloseHandle(connect);
        let _ = WinHttpCloseHandle(session);
        String::from_utf8(bytes).ok()
    }
}

pub fn parse_open_meteo_response(body: &str, city: &str, _celsius: bool) -> Option<WeatherData> {
    let parsed: OpenMeteoResponse = serde_json::from_str(body).ok()?;
    let cur = parsed.current?;
    let (condition, icon) = map_wmo_code(cur.weather_code);
    let rounded = cur.temperature_2m.round() as i32;
    Some(WeatherData {
        city: city.to_string(),
        temp_display: format!("{rounded}°"),
        condition: condition.to_string(),
        icon,
        loaded: true,
    })
}

fn map_wmo_code(code: i32) -> (&'static str, WeatherIcon) {
    match code {
        0 => ("Clear", WeatherIcon::Sun),
        1 | 2 => ("Partly Cloudy", WeatherIcon::PartlyCloudy),
        3 => ("Cloudy", WeatherIcon::Cloudy),
        45 | 48 => ("Foggy", WeatherIcon::Fog),
        51..=67 | 80..=82 => ("Rainy", WeatherIcon::Rain),
        71..=77 | 85 | 86 => ("Snow", WeatherIcon::Snow),
        95..=99 => ("Storm", WeatherIcon::Storm),
        _ => ("Fair", WeatherIcon::PartlyCloudy),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_open_meteo_current_weather_json() {
        let json = r#"{
            "latitude": 12.97,
            "longitude": 77.59,
            "current": {
                "temperature_2m": 28.6,
                "weather_code": 2
            }
        }"#;
        let data = parse_open_meteo_response(json, "Bengaluru", true).expect("parsed weather");
        assert_eq!(data.city, "Bengaluru");
        assert_eq!(data.temp_display, "29°");
        assert_eq!(data.condition, "Partly Cloudy");
        assert_eq!(data.icon, WeatherIcon::PartlyCloudy);
        assert!(data.loaded);
    }
}
