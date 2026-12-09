//! LaMa's model, an ONNX file, run by rten, a runtime in Rust alone, on rten's own thread pool, a
//! thread for each physical core. On Windows, on a CPU of 8 performance cores and 12 efficiency
//! cores, that was the fastest, 1.20 s a fill, where 8 threads took 1.35 s (step 11 of the plan for
//! the retouch tools). Windows slowed a process with no window in front down to save power, to 2.1
//! to 2.5 s a fill, so once the model is loaded, each of the pool's threads asks it not to, as a
//! fill is waited for.

use std::path::Path;

use anyhow::{Context as _, Result, anyhow, ensure};
use rten::{Model, ModelOptions, NodeId};
use rten_tensor::Tensor;

use super::{Inpaint, SIDE};

/// LaMa's model, loaded.
pub struct LamaModel {
    model: Model,
    image: NodeId,
    hole: NodeId,
    output: NodeId,
}

impl LamaModel {
    /// The model in the ONNX file at `path`: its operators are read with the 28 LaMa's graph has
    /// alone, which keeps rten to 2.7 MB of the executable, so a model with another fails to load,
    /// saying which. Its weights come into memory, about 220 MB for `lama_fp16.onnx`, whose fp16
    /// weights are widened as it loads. Reads a file of 100 MB or more, so call it off the UI
    /// thread.
    pub fn load(path: &Path) -> Result<Self> {
        let operators = rten::op_registry!(
            Add,
            BatchNormalization,
            Cast,
            Clip,
            Concat,
            ConstantOfShape,
            Conv,
            ConvTranspose,
            Cos,
            Div,
            Einsum,
            Gather,
            MatMul,
            Mul,
            Neg,
            Pad,
            Range,
            Relu,
            Reshape,
            Shape,
            Sigmoid,
            Sin,
            Slice,
            Sqrt,
            Squeeze,
            Sub,
            Transpose,
            Unsqueeze
        );
        let loaded = (|| -> Result<Self> {
            let model = ModelOptions::with_ops(operators)
                .load_file(path)
                .map_err(|error| anyhow!("{error}"))?;
            let node = |name: &str| {
                model
                    .node_id(name)
                    .map_err(|_| anyhow!("it has no input called {name}"))
            };
            let (image, hole) = (node("image")?, node("mask")?);
            let output = *model.output_ids().first().context("it has no output")?;
            Ok(Self {
                model,
                image,
                hole,
                output,
            })
        })();
        let loaded =
            loaded.with_context(|| format!("unable to load LaMa's model {}", path.display()))?;
        not_throttled();
        Ok(loaded)
    }
}

impl Inpaint for LamaModel {
    fn inpaint(&self, image: Vec<f32>, hole: Vec<f32>) -> Result<Vec<f32>> {
        let plane = SIDE * SIDE;
        ensure!(
            image.len() == 3 * plane && hole.len() == plane,
            "LaMa takes a picture {SIDE} pixels square"
        );
        let image = Tensor::from_data(&[1, 3, SIDE, SIDE], image);
        let hole = Tensor::from_data(&[1, 1, SIDE, SIDE], hole);
        let mut outputs = self
            .model
            .run(
                vec![(self.image, image.into()), (self.hole, hole.into())],
                &[self.output],
                None,
            )
            .map_err(|error| anyhow!("LaMa failed: {error}"))?;
        ensure!(!outputs.is_empty(), "LaMa gave nothing");
        let filled: Tensor<f32> = outputs
            .remove(0)
            .try_into()
            .map_err(|_| anyhow!("LaMa gave something other than a picture"))?;
        let filled = filled.into_data();
        ensure!(
            filled.len() == 3 * plane,
            "LaMa gave {} samples, not {}",
            filled.len(),
            3 * plane
        );
        Ok(filled)
    }
}

/// Asks Windows, once, not to throttle the threads of rten's pool, which runs the model.
fn not_throttled() {
    #[cfg(windows)]
    {
        static ASKED: std::sync::Once = std::sync::Once::new();
        ASKED.call_once(|| {
            rten::thread_pool().run(|| rayon::broadcast(|_| super::windows::not_throttled()));
        });
    }
}
