//! Loading and running the networks that ship inside the app.
use crate::gfx::Image;
use anyhow::{Context, Result, anyhow};
use rten::Model;
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;
use std::sync::OnceLock;

pub struct Net(Model);
pub struct Out {
    pub shape: Vec<usize>,
    pub v: Vec<f32>,
}
impl Net {
    pub fn run(&self, shape: [usize; 4], data: Vec<f32>) -> Result<Vec<Out>> {
        anyhow::ensure!(shape.iter().product::<usize>() == data.len(), "input shape");
        let x = NdTensor::from_data(shape, data);
        let id = *self.0.input_ids().first().context("model has no input")?;
        let out = self.0.run(vec![(id, x.view().into())], self.0.output_ids(), Some(rten::RunOptions::default().with_thread_pool(Some(crate::work::net_threads())))).map_err(|e| anyhow!("{e}"))?;
        out.into_iter()
            .map(|o| {
                let t: rten_tensor::Tensor<f32> = o.try_into().map_err(|e| anyhow!("{e:?}"))?;
                Ok(Out { shape: t.shape().to_vec(), v: t.to_vec() })
            })
            .collect()
    }
    /// The text a model carries under `key`.
    pub fn note(&self, key: &str) -> Option<String> {
        self.0.metadata().get(key).map(str::to_owned)
    }
}

pub fn open(slot: &'static OnceLock<Option<Net>>, bytes: &'static [u8]) -> Result<&'static Net> {
    slot.get_or_init(|| Model::load_static_slice(bytes).inspect_err(|e| log::error!("model: {e}")).ok().map(Net)).as_ref().context("model failed to load")
}
macro_rules! model {
    ($name:ident, $file:literal) => {
        fn $name() -> anyhow::Result<&'static $crate::ml::net::Net> {
            static S: std::sync::OnceLock<Option<$crate::ml::net::Net>> = std::sync::OnceLock::new();
            $crate::ml::net::open(&S, include_bytes!(concat!("../../../../assets/models/", $file)))
        }
    };
}
pub(crate) use model;

/// Picture to planar floats, one value per channel from `f`.
pub fn input(img: &Image, f: impl Fn([f32; 3], usize) -> f32) -> Vec<f32> {
    let n = (img.w * img.h) as usize;
    let mut t = vec![0f32; 3 * n];
    for (i, p) in img.px.chunks_exact(4).enumerate() {
        let rgb = [p[0] as f32, p[1] as f32, p[2] as f32];
        for c in 0..3 {
            t[c * n + i] = f(rgb, c);
        }
    }
    t
}
