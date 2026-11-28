//! Device D3D11 compartilhado entre captura, conversão e encoder.

use anyhow::{Context, Result};
use windows::core::Interface;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Win32::Foundation::{HMODULE, LUID};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIDevice, IDXGIFactory1};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;

#[derive(Clone)]
pub struct D3D {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    /// Mesmo device, embrulhado para as APIs WinRT (WGC).
    pub winrt_device: IDirect3DDevice,
    pub adapter_luid: LUID,
    pub adapter_name: String,
    /// "Placa / driver x.y.z.w": chave para lembrar qual modo de encoder funciona nesta placa.
    pub adapter_key: String,
}

// Os objetos D3D11 são free-threaded com multithread protection ligada.
unsafe impl Send for D3D {}
unsafe impl Sync for D3D {}

impl D3D {
    /// Cria o device no adaptador que controla `monitor` (ou no adaptador padrão).
    pub fn new(monitor: Option<HMONITOR>) -> Result<Self> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let adapter = pick_adapter(&factory, monitor)?;
            let desc = adapter.GetDesc1()?;
            let name_len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            let adapter_name = String::from_utf16_lossy(&desc.Description[..name_len]);

            let mut device = None;
            let mut context = None;
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .context("D3D11CreateDevice")?;
            let device = device.unwrap();
            let context = context.unwrap();
            // Media Foundation e WGC usam o device de outras threads.
            let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);

            let dxgi: IDXGIDevice = device.cast()?;
            let winrt_device: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
            let adapter_key = format!("{adapter_name} / driver {}", driver_version(&adapter));
            Ok(Self { device, context, winrt_device, adapter_luid: desc.AdapterLuid, adapter_name, adapter_key })
        }
    }
}

unsafe fn pick_adapter(factory: &IDXGIFactory1, monitor: Option<HMONITOR>) -> Result<IDXGIAdapter1> {
    if let Some(mon) = monitor {
        let mut i = 0;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            let mut o = 0;
            while let Ok(output) = adapter.EnumOutputs(o) {
                if output.GetDesc().map(|d| d.Monitor == mon).unwrap_or(false) {
                    return Ok(adapter);
                }
                o += 1;
            }
            i += 1;
        }
    }
    Ok(factory.EnumAdapters1(0)?)
}

unsafe fn driver_version(adapter: &IDXGIAdapter1) -> String {
    // A versão do driver de modo usuário vem empacotada em 4 campos de 16 bits.
    adapter
        .CheckInterfaceSupport(&windows::Win32::Graphics::Dxgi::IDXGIDevice::IID)
        .map(|v| {
            let v = v as u64;
            format!("{}.{}.{}.{}", v >> 48, (v >> 32) & 0xFFFF, (v >> 16) & 0xFFFF, v & 0xFFFF)
        })
        .unwrap_or_else(|_| "?".into())
}

/// Placas de vídeo do PC com fabricante, memória e versão do driver (para o diagnóstico).
pub fn describe_adapters() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        let mut i = 0;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            i += 1;
            let Ok(desc) = adapter.GetDesc1() else { continue };
            let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..len]);
            let vendor = match desc.VendorId {
                0x1002 => "AMD",
                0x10DE => "NVIDIA",
                0x8086 => "Intel",
                0x1414 => "Microsoft",
                _ => "?",
            };
            let driver = driver_version(&adapter);
            let mut outputs = 0;
            while adapter.EnumOutputs(outputs).is_ok() {
                outputs += 1;
            }
            out.push(format!(
                "{name} ({vendor}, {} MB de vídeo, driver {driver}, {outputs} monitor(es), LUID {:08x}:{:08x})",
                desc.DedicatedVideoMemory / (1024 * 1024),
                desc.AdapterLuid.HighPart,
                desc.AdapterLuid.LowPart
            ));
        }
    }
    out
}
