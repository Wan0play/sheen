//! Connection, Wi-Fi networks, Bluetooth.
use crate::util::{Actor, Event, InboxItem, InboxSender};
use crate::Post;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Devices::Bluetooth::*;
use windows::Devices::Enumeration::*;
use windows::Devices::Radios::*;
use windows::Networking::Connectivity::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::System::Threading::{WaitForMultipleObjects, INFINITE};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Wifi {
    pub ssid: String,
    /// 0–100.
    pub signal: u32,
    pub secure: bool,
    pub known: bool,
    pub connected: bool,
    /// What Windows calls it; not always the name of the network.
    pub profile: String,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Bluetooth {
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Net {
    pub online: bool,
    /// Name of the connection; the network's name on Wi-Fi.
    pub name: String,
    pub wireless: bool,
    /// 0–4.
    pub bars: u8,
    /// `None`: this computer has no such radio.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub networks: Vec<Wifi>,
    /// Windows wants the location permission before it lists networks.
    pub blocked: bool,
    /// The network that could not be joined last time.
    pub failed: Option<String>,
    pub devices: Vec<Bluetooth>,
}
#[derive(Clone, Debug)]
pub enum Cmd {
    Refresh,
    /// Look around for networks and devices.
    Scan,
    WifiPower(bool),
    BluetoothPower(bool),
    Connect(String, Option<String>),
    /// See whether joining this network has worked; so many looks are left.
    Check(String, u8),
    Disconnect,
}

enum Internal {
    User(Cmd),
    Radios(Option<bool>, Option<bool>),
    Bluetooth(Vec<Bluetooth>),
}

static NET_ACTOR: Mutex<Option<Actor<Internal>>> = Mutex::new(None);

fn radio(kind: RadioKind) -> Option<Radio> {
    Radio::GetRadiosAsync().ok()?.join().ok()?.into_iter().find(|r| r.Kind().is_ok_and(|k| k == kind))
}
fn power(kind: RadioKind, on: bool) {
    let _ = Radio::RequestAccessAsync().and_then(|a| a.join());
    if let Some(r) = radio(kind) {
        let _ = r.SetStateAsync(if on { RadioState::On } else { RadioState::Off }).and_then(|a| a.join());
    }
}

fn status(n: &mut Net) {
    (n.online, n.name, n.wireless, n.bars) = (false, String::new(), false, 0);
    let Ok(p) = NetworkInformation::GetInternetConnectionProfile() else { return };
    n.online = p.GetNetworkConnectivityLevel().is_ok_and(|l| l == NetworkConnectivityLevel::InternetAccess);
    n.wireless = p.IsWlanConnectionProfile().unwrap_or(false);
    n.name = p.ProfileName().map(|s| s.to_string()).unwrap_or_default();
    n.bars = p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(4).min(4);
}

#[derive(Clone)]
struct ScannedNet {
    wifi: Wifi,
    interface: GUID,
    auth: i32,
    cipher: i32,
}

struct Wlan {
    handle: HANDLE,
    interfaces: Vec<GUID>,
}
impl Wlan {
    fn open() -> Option<Wlan> {
        unsafe {
            let (mut v, mut h) = (0, HANDLE::default());
            if WlanOpenHandle(2, None, &mut v, &mut h) != 0 {
                return None;
            }
            let mut l = std::ptr::null_mut();
            if WlanEnumInterfaces(h, None, &mut l) != 0 || l.is_null() {
                let _ = WlanCloseHandle(h, None);
                return None;
            }
            let count = (*l).dwNumberOfItems as usize;
            let infos = std::slice::from_raw_parts((*l).InterfaceInfo.as_ptr(), count);
            let interfaces: Vec<GUID> = infos.iter().map(|i| i.InterfaceGuid).collect();
            WlanFreeMemory(l as _);
            if interfaces.is_empty() {
                let _ = WlanCloseHandle(h, None);
                return None;
            }
            Some(Wlan { handle: h, interfaces })
        }
    }

    fn scan_and_wait(&self, stop_evt: &Event) {
        if self.interfaces.is_empty() {
            return;
        }
        unsafe extern "system" fn notify_cb(data: *mut L2_NOTIFICATION_DATA, ctx: *mut c_void) {
            if data.is_null() || ctx.is_null() {
                return;
            }
            let data = unsafe { &*data };
            if data.NotificationSource == WLAN_NOTIFICATION_SOURCE_ACM
                && (data.NotificationCode == wlan_notification_acm_scan_complete.0 as u32 || data.NotificationCode == wlan_notification_acm_scan_fail.0 as u32)
            {
                let evt = unsafe { &*(ctx as *const Event) };
                let _ = evt.set();
            }
        }
        let Ok(scan_evt) = Event::new_auto(None) else { return };
        let ctx_ptr = (&scan_evt as *const Event) as *mut c_void;
        let registered = unsafe { WlanRegisterNotification(self.handle, WLAN_NOTIFICATION_SOURCE_ACM, true, Some(notify_cb), Some(ctx_ptr), None, None) == 0 };
        for iface in &self.interfaces {
            let _ = scan_evt.reset();
            let r = unsafe { WlanScan(self.handle, iface, None, None, None) };
            if r == 0 && registered {
                let handles = [stop_evt.handle(), scan_evt.handle()];
                let waited = unsafe { WaitForMultipleObjects(&handles, false, 3500) };
                if waited == WAIT_OBJECT_0 {
                    break;
                }
            }
        }
        if registered {
            unsafe {
                let _ = WlanRegisterNotification(self.handle, WLAN_NOTIFICATION_SOURCE_NONE, true, None, None, None, None);
            }
        }
    }

    fn list_detailed(&self) -> std::result::Result<Vec<ScannedNet>, u32> {
        let mut out: Vec<ScannedNet> = vec![];
        let mut last_err: Option<u32> = None;
        let mut any_ok = false;
        unsafe {
            for &iface in &self.interfaces {
                let mut l = std::ptr::null_mut();
                let r = WlanGetAvailableNetworkList(self.handle, &iface, 0, None, &mut l);
                if r != 0 || l.is_null() {
                    last_err = Some(r);
                    continue;
                }
                any_ok = true;
                for n in std::slice::from_raw_parts((*l).Network.as_ptr(), (*l).dwNumberOfItems as usize) {
                    let s = &n.dot11Ssid;
                    let ssid = String::from_utf8_lossy(&s.ucSSID[..(s.uSSIDLength as usize).min(32)]).into_owned();
                    if ssid.is_empty() {
                        continue;
                    }
                    let w = Wifi {
                        ssid,
                        signal: n.wlanSignalQuality,
                        secure: n.bSecurityEnabled.as_bool(),
                        known: n.dwFlags & 2 != 0,
                        connected: n.dwFlags & 1 != 0,
                        profile: crate::util::text(&n.strProfileName),
                    };
                    let auth = n.dot11DefaultAuthAlgorithm.0;
                    let cipher = n.dot11DefaultCipherAlgorithm.0;
                    match out.iter_mut().find(|o| o.wifi.ssid == w.ssid) {
                        Some(o) => {
                            if w.connected || (w.signal > o.wifi.signal && !o.wifi.connected) {
                                o.interface = iface;
                                o.auth = auth;
                                o.cipher = cipher;
                            }
                            o.wifi.signal = o.wifi.signal.max(w.signal);
                            o.wifi.known |= w.known;
                            // Two different ones can have the same name. Better to ask for a password in vain.
                            o.wifi.secure |= w.secure;
                            if o.wifi.profile.is_empty() {
                                o.wifi.profile = w.profile;
                            }
                            o.wifi.connected |= w.connected;
                        }
                        None => out.push(ScannedNet { wifi: w, interface: iface, auth, cipher }),
                    }
                }
                WlanFreeMemory(l as _);
            }
        }
        if !any_ok {
            return Err(last_err.unwrap_or(ERROR_NOT_FOUND.0));
        }
        out.sort_by_key(|w| (!w.wifi.connected, !w.wifi.known, std::cmp::Reverse(w.wifi.signal)));
        Ok(out)
    }

    fn list(&self) -> std::result::Result<Vec<Wifi>, u32> {
        self.list_detailed().map(|v| v.into_iter().map(|s| s.wifi).collect())
    }

    /// `true` when a new password is being tried.
    fn connect(&self, ssid: &str, password: Option<&str>) -> bool {
        let list = self.list_detailed().unwrap_or_default();
        // Gone since the list was shown.
        let Some(w) = list.iter().find(|w| w.wifi.ssid == ssid) else { return false };
        let iface = w.interface;
        let save = |xml: String, replace: bool| unsafe {
            let mut why = 0;
            WlanSetProfile(self.handle, &iface, 0, &HSTRING::from(xml), None, replace, None, &mut why);
        };
        let name = match password {
            Some(p) => {
                save(profile_for(ssid, p, w.auth, w.cipher), true);
                ssid
            }
            None if w.wifi.known => &w.wifi.profile,
            None if !w.wifi.secure => {
                save(profile_for(ssid, "", w.auth, w.cipher), false);
                ssid
            }
            None => return false,
        };
        let name = HSTRING::from(name);
        let c = WLAN_CONNECTION_PARAMETERS { wlanConnectionMode: wlan_connection_mode_profile, strProfile: PCWSTR(name.as_ptr()), dot11BssType: dot11_BSS_type_any, ..Default::default() };
        unsafe { WlanConnect(self.handle, &iface, &c, None) };
        password.is_some()
    }
    fn forget(&self, profile: &str) {
        let h = HSTRING::from(profile);
        for iface in &self.interfaces {
            unsafe {
                WlanDeleteProfile(self.handle, iface, &h, None);
            }
        }
    }
    fn disconnect_all(&self) {
        for iface in &self.interfaces {
            unsafe {
                WlanDisconnect(self.handle, iface, None);
            }
        }
    }
}
impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.handle, None);
        }
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn encryption_name(cipher: i32, default: &str) -> &'static str {
    if cipher == DOT11_CIPHER_ALGO_TKIP.0 {
        "TKIP"
    } else if cipher == DOT11_CIPHER_ALGO_CCMP.0 {
        "AES"
    } else if cipher == DOT11_CIPHER_ALGO_GCMP_256.0 {
        "GCMP256"
    } else if cipher == DOT11_CIPHER_ALGO_WEP.0 || cipher == DOT11_CIPHER_ALGO_WEP40.0 || cipher == DOT11_CIPHER_ALGO_WEP104.0 {
        "WEP"
    } else if cipher == DOT11_CIPHER_ALGO_NONE.0 {
        "none"
    } else {
        match default {
            "TKIP" => "TKIP",
            "WEP" => "WEP",
            "none" => "none",
            _ => "AES",
        }
    }
}

fn profile_for(ssid: &str, password: &str, auth: i32, cipher: i32) -> String {
    let s = xml_escape(ssid);
    let security = if password.is_empty() {
        "<authEncryption><authentication>open</authentication><encryption>none</encryption><useOneX>false</useOneX></authEncryption>".to_string()
    } else {
        let p = xml_escape(password);
        let (auth_tag, enc_tag, key_type) = if auth == DOT11_AUTH_ALGO_WPA3_SAE.0 || auth == DOT11_AUTH_ALGO_WPA3_ENT.0 || auth == DOT11_AUTH_ALGO_WPA3_ENT_192.0 {
            ("WPA3SAE", encryption_name(cipher, "AES"), "passPhrase")
        } else if auth == DOT11_AUTH_ALGO_WPA_PSK.0 || auth == DOT11_AUTH_ALGO_WPA.0 {
            ("WPAPSK", encryption_name(cipher, "TKIP"), "passPhrase")
        } else if auth == DOT11_AUTH_ALGO_80211_SHARED_KEY.0 {
            ("shared", "WEP", "networkKey")
        } else if auth == DOT11_AUTH_ALGO_80211_OPEN.0 && matches!(encryption_name(cipher, "AES"), "WEP") {
            ("open", "WEP", "networkKey")
        } else {
            ("WPA2PSK", encryption_name(cipher, "AES"), "passPhrase")
        };
        format!(
            "<authEncryption><authentication>{auth_tag}</authentication><encryption>{enc_tag}</encryption><useOneX>false</useOneX></authEncryption><sharedKey><keyType>{key_type}</keyType><protected>false</protected><keyMaterial>{p}</keyMaterial></sharedKey>"
        )
    };
    // Anybody can put up an open network with the same name, so those are never joined unasked.
    let mode = if password.is_empty() { "manual" } else { "auto" };
    format!(
        "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{s}</name><SSIDConfig><SSID><name>{s}</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>{mode}</connectionMode><MSM><security>{security}</security></MSM></WLANProfile>"
    )
}

#[cfg(test)]
fn profile(ssid: &str, password: &str) -> String {
    profile_for(ssid, password, DOT11_AUTH_ALGO_RSNA_PSK.0, DOT11_CIPHER_ALGO_CCMP.0)
}

fn paired() -> Vec<Bluetooth> {
    const CONNECTED: &HSTRING = h!("System.Devices.Aep.IsConnected");
    const BATTERY: &HSTRING = h!("{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2");
    let ask = |selector: Result<HSTRING>| -> Result<Vec<Bluetooth>> {
        let props: windows_collections::IIterable<HSTRING> = vec![CONNECTED.clone()].into();
        let all = DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&selector?, &props)?.join()?;
        Ok(all
            .into_iter()
            .filter_map(|d| {
                let on = d.Properties().ok()?.Lookup(CONNECTED).ok().and_then(|v| v.cast::<windows::Foundation::IReference<bool>>().ok()?.Value().ok()).unwrap_or(false);
                Some(Bluetooth { name: d.Name().ok()?.to_string(), connected: on, battery: None })
            })
            .collect())
    };
    let mut out = ask(BluetoothDevice::GetDeviceSelectorFromPairingState(true)).unwrap_or_default();
    for d in ask(BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)).unwrap_or_default() {
        match out.iter_mut().find(|o| o.name == d.name) {
            Some(o) => o.connected |= d.connected,
            None => out.push(d),
        }
    }
    // Battery levels hang on a driver-level device with a similar name.
    if out.iter().any(|d| d.connected) {
        let levels = || -> Result<Vec<(String, u8)>> {
            let props: windows_collections::IIterable<HSTRING> = vec![BATTERY.clone()].into();
            let all = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(h!("System.Devices.DeviceInstanceId:~<\"BTH\""), &props, DeviceInformationKind::Device)?.join()?;
            Ok(all
                .into_iter()
                .filter_map(|d| {
                    let v = d.Properties().ok()?.Lookup(BATTERY).ok()?.cast::<windows::Foundation::IReference<u8>>().ok()?.Value().ok()?;
                    Some((d.Name().ok()?.to_string(), v))
                })
                .collect())
        };
        for (name, v) in levels().unwrap_or_default() {
            if let Some(d) = out.iter_mut().find(|d| d.connected && name.starts_with(&d.name)) {
                d.battery = Some(v.min(100));
            }
        }
    }
    out.retain(|d| !d.name.is_empty());
    out.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    out
}

fn spawn_radio_refresh(own: &InboxSender<Internal>, in_flight: &Arc<AtomicBool>) {
    if in_flight.swap(true, Relaxed) {
        return;
    }
    let tx = own.clone();
    let flag = in_flight.clone();
    crate::util::thread("net-radios", move || {
        let on = |k| radio(k).map(|r| r.State().is_ok_and(|s| s == RadioState::On));
        let _ = tx.send(Some(Internal::Radios(on(RadioKind::WiFi), on(RadioKind::Bluetooth))));
        flag.store(false, Relaxed);
    });
}

fn spawn_bt_scan(own: &InboxSender<Internal>, in_flight: &Arc<AtomicBool>) {
    if in_flight.swap(true, Relaxed) {
        return;
    }
    let tx = own.clone();
    let flag = in_flight.clone();
    crate::util::thread("net-bt", move || {
        let list = paired();
        let _ = tx.send(Some(Internal::Bluetooth(list)));
        flag.store(false, Relaxed);
    });
}

pub fn start(post: Post<Net>) -> Sender<Cmd> {
    stop();
    let Ok((actor, user_tx)) = Actor::<Internal>::spawn_mapped("network", Internal::User, move |own, inbox, stop_evt| {
        let send = own.clone();
        let net_token = NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(move |_| {
            let _ = send.send(Some(Internal::User(Cmd::Refresh)));
            Ok(())
        }));
        let mut radios = Vec::new();
        // Register radio state change handlers off the actor startup path to avoid blocking on WinRT `.join()`.
        let (rt_tx, rt_rx) = channel();
        let own_r = own.clone();
        crate::util::thread("net-radio-init", move || {
            let mut list = Vec::new();
            for kind in [RadioKind::WiFi, RadioKind::Bluetooth] {
                if let Some(r) = radio(kind) {
                    let send = own_r.clone();
                    if let Ok(tok) = r.StateChanged(&windows::Foundation::TypedEventHandler::new(move |_, _| {
                        let _ = send.send(Some(Internal::User(Cmd::Refresh)));
                        Ok(())
                    })) {
                        list.push((r, tok));
                    }
                }
            }
            let _ = rt_tx.send(list);
            let _ = own_r.send(Some(Internal::User(Cmd::Refresh)));
        });

        let radio_flight = Arc::new(AtomicBool::new(false));
        let bt_flight = Arc::new(AtomicBool::new(false));
        let mut net = Net::default();
        let mut last = None;
        let mut msg = Internal::User(Cmd::Refresh);

        while !stop_evt.wait(0) {
            if let Ok(r) = rt_rx.try_recv() {
                radios.extend(r);
            }
            let mut scan_wifi = false;
            let mut scan_bt = false;
            match msg {
                Internal::User(Cmd::Refresh) => {
                    spawn_radio_refresh(&own, &radio_flight);
                }
                Internal::User(Cmd::Scan) => {
                    spawn_radio_refresh(&own, &radio_flight);
                    scan_wifi = true;
                    scan_bt = true;
                }
                Internal::User(Cmd::WifiPower(on)) => {
                    let tx = own.clone();
                    crate::util::thread("net-wifi-pwr", move || {
                        power(RadioKind::WiFi, on);
                        let _ = tx.send(Some(Internal::User(Cmd::Refresh)));
                    });
                }
                Internal::User(Cmd::BluetoothPower(on)) => {
                    let tx = own.clone();
                    crate::util::thread("net-bt-pwr", move || {
                        power(RadioKind::Bluetooth, on);
                        let _ = tx.send(Some(Internal::User(Cmd::Refresh)));
                    });
                }
                Internal::User(Cmd::Connect(ssid, pw)) => {
                    net.failed = None;
                    if Wlan::open().is_some_and(|w| w.connect(&ssid, pw.as_deref())) {
                        later(&own, &stop_evt, 1500, Cmd::Check(ssid, 10));
                    }
                    later(&own, &stop_evt, 2500, Cmd::Scan);
                }
                Internal::User(Cmd::Check(ssid, left)) => {
                    if let Some(w) = Wlan::open() {
                        let on = w.list().is_ok_and(|l| l.iter().any(|w| w.ssid == ssid && w.connected));
                        if on {
                            later(&own, &stop_evt, 0, Cmd::Scan);
                        } else if left > 0 {
                            later(&own, &stop_evt, 1500, Cmd::Check(ssid, left - 1));
                        } else {
                            // A wrong password must not stay, or nobody would be asked for the right one.
                            w.forget(&ssid);
                            net.failed = Some(ssid);
                            later(&own, &stop_evt, 0, Cmd::Scan);
                        }
                    }
                }
                Internal::User(Cmd::Disconnect) => {
                    if let Some(w) = Wlan::open() {
                        w.disconnect_all();
                    }
                }
                Internal::Radios(wifi, bt) => {
                    net.wifi = wifi;
                    net.bluetooth = bt;
                    if bt != Some(true) {
                        net.devices.clear();
                    }
                }
                Internal::Bluetooth(devices) => {
                    net.devices = if net.bluetooth == Some(true) { devices } else { vec![] };
                }
            }
            status(&mut net);
            if scan_wifi {
                if let Some(w) = Wlan::open() {
                    w.scan_and_wait(&stop_evt);
                    if !stop_evt.wait(0) {
                        match w.list() {
                            Ok(l) => (net.networks, net.blocked) = (l, false),
                            Err(e) => net.blocked = e == ERROR_ACCESS_DENIED.0,
                        }
                    }
                }
            }
            if scan_bt && net.bluetooth == Some(true) {
                spawn_bt_scan(&own, &bt_flight);
            }
            if last.as_ref() != Some(&net) {
                last = Some(net.clone());
                post(net.clone());
            }
            msg = match inbox.recv(&stop_evt, INFINITE) {
                InboxItem::Item(c) => c,
                InboxItem::Closed | InboxItem::Stopped | InboxItem::Timeout => break,
            };
        }
        if let Ok(tok) = net_token {
            let _ = NetworkInformation::RemoveNetworkStatusChanged(tok);
        }
        if let Ok(r) = rt_rx.try_recv() {
            radios.extend(r);
        }
        for (r, tok) in radios {
            let _ = r.RemoveStateChanged(tok);
        }
    }) else {
        return channel().0;
    };

    *NET_ACTOR.lock().unwrap_or_else(|e| e.into_inner()) = Some(actor);
    user_tx
}

/// Stop the network watcher actor and join its thread deterministically.
pub fn stop() {
    if let Some(mut a) = NET_ACTOR.lock().unwrap_or_else(|e| e.into_inner()).take() {
        a.stop();
    }
}

fn later(tx: &InboxSender<Internal>, stop_evt: &Arc<Event>, ms: u64, c: Cmd) {
    let tx = tx.clone();
    let stop_evt = stop_evt.clone();
    std::thread::spawn(move || {
        if ms > 0 && stop_evt.wait(ms.min(u32::MAX as u64) as u32) {
            return;
        }
        if !stop_evt.wait(0) {
            let _ = tx.send(Some(Internal::User(c)));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_break_the_profile() {
        let p = profile("a<b>&\"c", "p&<w");
        assert!(p.contains("<name>a&lt;b&gt;&amp;&quot;c</name>") && p.contains("<keyMaterial>p&amp;&lt;w</keyMaterial>"));
        let open = profile("open", "");
        assert!(!open.contains("sharedKey") && open.contains(">manual<") && p.contains(">auto<"));
    }

    #[test]
    fn dynamic_wifi_profiles_support_wpa3_wpa2_wpa_wep_and_open() {
        let wpa3 = profile_for("Corp3", "secret123", DOT11_AUTH_ALGO_WPA3_SAE.0, DOT11_CIPHER_ALGO_CCMP.0);
        assert!(wpa3.contains("<authentication>WPA3SAE</authentication>"));
        assert!(wpa3.contains("<encryption>AES</encryption>"));

        let wpa3_gcmp = profile_for("CorpGcmp", "secret123", DOT11_AUTH_ALGO_WPA3_SAE.0, DOT11_CIPHER_ALGO_GCMP_256.0);
        assert!(wpa3_gcmp.contains("<encryption>GCMP256</encryption>"));

        let wpa = profile_for("LegacyWpa", "pw", DOT11_AUTH_ALGO_WPA_PSK.0, DOT11_CIPHER_ALGO_TKIP.0);
        assert!(wpa.contains("<authentication>WPAPSK</authentication>"));
        assert!(wpa.contains("<encryption>TKIP</encryption>"));

        let wep = profile_for("OldWep", "12345", DOT11_AUTH_ALGO_80211_SHARED_KEY.0, DOT11_CIPHER_ALGO_WEP.0);
        assert!(wep.contains("<authentication>shared</authentication>"));
        assert!(wep.contains("<encryption>WEP</encryption>"));
        assert!(wep.contains("<keyType>networkKey</keyType>"));

        let open = profile_for("Cafe", "", DOT11_AUTH_ALGO_80211_OPEN.0, DOT11_CIPHER_ALGO_NONE.0);
        assert!(open.contains("<authentication>open</authentication>"));
        assert!(open.contains("<encryption>none</encryption>"));
    }

    #[test]
    fn stop_completes_immediately_while_sender_is_held() {
        let tx = start(Arc::new(|_| {}));
        std::thread::sleep(std::time::Duration::from_millis(80));
        let t = std::time::Instant::now();
        stop();
        assert!(t.elapsed() < std::time::Duration::from_secs(2));
        drop(tx);
    }
}
