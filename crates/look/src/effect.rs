//! Efectos de Direct2D descritos para el compositor de Windows. Él los ejecuta; aquí solo se le dice cuáles.
use windows::core::{implement_decl, Error, Interface, Result, GUID, HSTRING, PCWSTR};
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl};
use windows::Win32::Foundation::{E_BOUNDS, E_INVALIDARG};
use windows::Win32::Graphics::Direct2D::{CLSID_D2D12DAffineTransform, CLSID_D2D1Saturation};
use windows::Win32::System::WinRT::Graphics::Direct2D::*;

#[derive(Clone)]
enum Prop {
    Real(f32),
    Int(u32),
    List(Vec<f32>),
}
/// Lo que no cambia desde que se crea y cuya cuenta de referencias es atómica: el compositor lo lee desde sus hilos.
pub struct Fixed<T>(pub T);
unsafe impl<T> Send for Fixed<T> {}
unsafe impl<T> Sync for Fixed<T> {}

struct Effect {
    name: HSTRING,
    id: GUID,
    props: Vec<Prop>,
    source: Fixed<IGraphicsEffectSource>,
    /// Propiedad que se podrá cambiar después sin rehacer el efecto: nombre e índice.
    live: Option<(&'static str, u32)>,
}
implement_decl! { impl Effect as Effect_Impl: [IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop] }
impl IGraphicsEffectSource_Impl for Effect_Impl {}
impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(self.name.clone())
    }
    fn SetName(&self, _: &HSTRING) -> Result<()> {
        Ok(())
    }
}
impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.id)
    }
    fn GetNamedPropertyMapping(&self, name: &PCWSTR, index: *mut u32, mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> Result<()> {
        let asked = unsafe { name.to_string() }.unwrap_or_default();
        match self.live {
            Some((n, i)) if n == asked && !index.is_null() && !mapping.is_null() => unsafe {
                *index = i;
                *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
                Ok(())
            },
            _ => Err(E_INVALIDARG.into()),
        }
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.props.len() as u32)
    }
    fn GetProperty(&self, i: u32) -> Result<IPropertyValue> {
        match self.props.get(i as usize).ok_or_else(|| Error::from(E_BOUNDS))? {
            Prop::Real(v) => PropertyValue::CreateSingle(*v),
            Prop::Int(v) => PropertyValue::CreateUInt32(*v),
            Prop::List(v) => PropertyValue::CreateSingleArray(v),
        }?
        .cast()
    }
    fn GetSource(&self, i: u32) -> Result<IGraphicsEffectSource> {
        if i == 0 { Ok(self.source.0.clone()) } else { Err(E_BOUNDS.into()) }
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

pub fn saturation(src: IGraphicsEffectSource, v: f32) -> IGraphicsEffectSource {
    Effect { name: HSTRING::new(), id: CLSID_D2D1Saturation, props: vec![Prop::Real(v)], source: Fixed(src), live: None }.into()
}
/// La matriz se cambia en marcha con `<name>.TransformMatrix`.
pub fn affine(name: &str, src: IGraphicsEffectSource) -> IGraphicsEffectSource {
    // Interpolación lineal, borde suave, identidad, nitidez.
    let props = vec![Prop::Int(1), Prop::Int(0), Prop::List(vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), Prop::Real(1.0)];
    Effect { name: name.into(), id: CLSID_D2D12DAffineTransform, props, source: Fixed(src), live: Some(("TransformMatrix", 2)) }.into()
}
