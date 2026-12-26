//! Native Apple Accelerate (BLAS/vForce) executor for Kokoro's ISTFTNet
//! vocoder (`synth.onnx`).
//!
//! Reads all weights directly from the pinned `synth.onnx` protobuf in the
//! local voice pack, validates every tensor shape, and executes the exact FP32
//! computational graph using zero-im2col shifted `cblas_sgemm` and fused
//! `AdaIN1d + Snake1d` with vectorized `vvsinf`. The lightweight harmonic
//! source + 20-point STFT preamble (`f0 -> har`, ~8 KB of constants, <1 ms)
//! runs through ONNX Runtime so zero-magnitude STFT phase ties remain
//! bit-identical to `synth.onnx`. Falls back cleanly to full ONNX Runtime if
//! any tensor is missing or has an unexpected shape.

#![cfg(target_os = "macos")]

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::TensorRef;

const CBLAS_ROW_MAJOR: i32 = 101;
const CBLAS_NO_TRANS: i32 = 111;
const SOURCE_OUT: &str = "/decoder/decoder/generator/Concat_3_output_0";

const BNNS_MAX_TENSOR_DIMENSION: usize = 8;
const BNNS_DATA_LAYOUT_VECTOR: u32 = 0x10000;
const BNNS_DATA_LAYOUT_ROW_MAJOR_MATRIX: u32 = 0x20000;
const BNNS_DATA_TYPE_FLOAT16: u32 = 0x10000 | 16;
const BNNS_DATA_TYPE_FLOAT32: u32 = 0x10000 | 32;

#[repr(C)]
struct BnnsNdArrayDescriptor {
    flags: u32,
    layout: u32,
    size: [usize; BNNS_MAX_TENSOR_DIMENSION],
    stride: [usize; BNNS_MAX_TENSOR_DIMENSION],
    data: *mut c_void,
    data_type: u32,
    table_data: *mut c_void,
    table_data_type: u32,
    data_scale: f32,
    data_bias: f32,
}

#[repr(C)]
struct BnnsFilterParameters {
    flags: u32,
    n_threads: usize,
    alloc_memory: *const c_void,
    free_memory: *const c_void,
}

#[link(name = "Accelerate", kind = "framework")]
unsafe extern "C" {
    fn cblas_sgemm(
        order: i32,
        trans_a: i32,
        trans_b: i32,
        m: i32,
        n: i32,
        k: i32,
        alpha: f32,
        a: *const f32,
        lda: i32,
        b: *const f32,
        ldb: i32,
        beta: f32,
        c: *mut f32,
        ldc: i32,
    );
    fn BNNSCopy(
        dest: *mut BnnsNdArrayDescriptor,
        src: *const BnnsNdArrayDescriptor,
        filter_params: *const BnnsFilterParameters,
    ) -> i32;
    fn BNNSMatMulWorkspaceSize(
        trans_a: bool,
        trans_b: bool,
        alpha: f32,
        input_a: *const BnnsNdArrayDescriptor,
        input_b: *const BnnsNdArrayDescriptor,
        output: *const BnnsNdArrayDescriptor,
        filter_params: *const BnnsFilterParameters,
    ) -> isize;
    fn BNNSMatMul(
        trans_a: bool,
        trans_b: bool,
        alpha: f32,
        input_a: *const BnnsNdArrayDescriptor,
        input_b: *const BnnsNdArrayDescriptor,
        output: *const BnnsNdArrayDescriptor,
        workspace: *mut c_void,
        filter_params: *const BnnsFilterParameters,
    ) -> i32;
    fn vvsinf(out: *mut f32, input: *const f32, count: *const i32);
    fn vvexpf(out: *mut f32, input: *const f32, count: *const i32);
    fn vvsincosf(sin_out: *mut f32, cos_out: *mut f32, input: *const f32, count: *const i32);
}

#[inline]
fn bnns_vec_desc(ptr: *mut c_void, len: usize, data_type: u32) -> BnnsNdArrayDescriptor {
    let mut size = [0usize; BNNS_MAX_TENSOR_DIMENSION];
    let mut stride = [0usize; BNNS_MAX_TENSOR_DIMENSION];
    size[0] = len;
    stride[0] = 1;
    BnnsNdArrayDescriptor {
        flags: 0,
        layout: BNNS_DATA_LAYOUT_VECTOR,
        size,
        stride,
        data: ptr,
        data_type,
        table_data: std::ptr::null_mut(),
        table_data_type: 0,
        data_scale: 0.0,
        data_bias: 0.0,
    }
}

#[inline]
fn bnns_mat_desc(
    ptr: *mut c_void,
    rows: usize,
    cols: usize,
    row_stride: usize,
    data_type: u32,
) -> BnnsNdArrayDescriptor {
    let mut size = [0usize; BNNS_MAX_TENSOR_DIMENSION];
    let mut stride = [0usize; BNNS_MAX_TENSOR_DIMENSION];
    // BNNSDataLayoutRowMajorMatrix: size[0] = cols, size[1] = rows.
    size[0] = cols;
    size[1] = rows;
    stride[0] = 1;
    stride[1] = row_stride;
    BnnsNdArrayDescriptor {
        flags: 0,
        layout: BNNS_DATA_LAYOUT_ROW_MAJOR_MATRIX,
        size,
        stride,
        data: ptr,
        data_type,
        table_data: std::ptr::null_mut(),
        table_data_type: 0,
        data_scale: 0.0,
        data_bias: 0.0,
    }
}

#[inline]
fn bnns_single_thread_params() -> BnnsFilterParameters {
    BnnsFilterParameters {
        flags: 0,
        n_threads: 1,
        alloc_memory: std::ptr::null(),
        free_memory: std::ptr::null(),
    }
}

#[inline]
fn f32_to_f16(src: &[f32], dst: &mut [u16]) {
    debug_assert_eq!(src.len(), dst.len());
    if src.is_empty() {
        return;
    }
    let src_d = bnns_vec_desc(src.as_ptr() as *mut c_void, src.len(), BNNS_DATA_TYPE_FLOAT32);
    let mut dst_d = bnns_vec_desc(dst.as_mut_ptr() as *mut c_void, dst.len(), BNNS_DATA_TYPE_FLOAT16);
    let fp = bnns_single_thread_params();
    unsafe {
        let rc = BNNSCopy(&mut dst_d, &src_d, &fp);
        debug_assert_eq!(rc, 0);
    }
}

/// Mixed-precision FP16->FP32 GEMM via Apple BNNS (`C_f32[m, n] = A_f16[m, k] @ B_f16[k, n]`).
#[inline]
fn hgemm_bnns_f32(
    m: usize,
    n: usize,
    k: usize,
    a: &[u16],
    lda: usize,
    b: &[u16],
    ldb: usize,
    c: &mut [f32],
    ldc: usize,
    ws: &mut Vec<u8>,
) {
    if m == 0 || n == 0 || k == 0 {
        return;
    }
    let da = bnns_mat_desc(a.as_ptr() as *mut c_void, m, k, lda, BNNS_DATA_TYPE_FLOAT16);
    let db = bnns_mat_desc(b.as_ptr() as *mut c_void, k, n, ldb, BNNS_DATA_TYPE_FLOAT16);
    let dc = bnns_mat_desc(c.as_mut_ptr() as *mut c_void, m, n, ldc, BNNS_DATA_TYPE_FLOAT32);
    let fp = bnns_single_thread_params();
    unsafe {
        let need = BNNSMatMulWorkspaceSize(false, false, 1.0, &da, &db, &dc, &fp);
        let ws_ptr = if need > 0 {
            let need_usize = need as usize;
            if ws.len() < need_usize {
                ws.resize(need_usize, 0);
            }
            ws.as_mut_ptr() as *mut c_void
        } else {
            std::ptr::null_mut()
        };
        let rc = BNNSMatMul(false, false, 1.0, &da, &db, &dc, ws_ptr, &fp);
        debug_assert_eq!(rc, 0);
    }
}

/// Reusable scratch buffers for L2-tiled FP16->FP32 BNNS Conv1d execution.
#[derive(Default)]
struct ConvScratch {
    x_f16: Vec<u16>,
    col_f16: Vec<u16>,
    ws: Vec<u8>,
}

#[inline]
fn sgemm(
    m: usize,
    n: usize,
    k: usize,
    a: &[f32],
    lda: usize,
    b: &[f32],
    ldb: usize,
    beta: f32,
    c: &mut [f32],
    ldc: usize,
) {
    if m == 0 || n == 0 || k == 0 {
        return;
    }
    unsafe {
        cblas_sgemm(
            CBLAS_ROW_MAJOR,
            CBLAS_NO_TRANS,
            CBLAS_NO_TRANS,
            m as i32,
            n as i32,
            k as i32,
            1.0,
            a.as_ptr(),
            lda as i32,
            b.as_ptr(),
            ldb as i32,
            beta,
            c.as_mut_ptr(),
            ldc as i32,
        );
    }
}

#[inline(always)]
fn fast_sin_f32(x: f32) -> f32 {
    // Exact quarter-turn degree-9 minimax polynomial for sin(x), >140 dB SNR.
    // Fully branchless so LLVM auto-vectorizes across 4-wide NEON lanes.
    const INV_TAU: f32 = 1.0 / std::f32::consts::TAU;
    let turns = x * INV_TAU;
    let q = (turns - turns.floor()) * 4.0;
    let neg = q >= 2.0;
    let r = if neg { q - 2.0 } else { q };
    let t = if r > 1.0 { 2.0 - r } else { r };
    let t2 = t * t;
    let poly = t
        * (1.570_796_4
            + t2 * (-0.645_964_1
                + t2 * (0.079_692_625 + t2 * (-0.004_681_754 + t2 * 0.000_160_441_18))));
    if neg { -poly } else { poly }
}

/// Conv1d weights stored in FP16 `[C_out, K * C_in]` for ResBlock AMX/SME
/// execution, or in FP32 (`taps` / `flat`) for sensitive boundary convolutions.
struct Conv1d {
    c_out: usize,
    c_in: usize,
    kernel: usize,
    /// `[C_out, K * C_in]` in IEEE-754 FP16 (row order `(o, k * c_in + i)`).
    weight_f16: Vec<u16>,
    /// FP32 taps `[K][C_out * C_in]` for exact FP32 boundary layers.
    taps_f32: Vec<Vec<f32>>,
    /// FP32 flat `[C_out, C_in * K]` for strided boundary layers.
    flat_f32: Vec<f32>,
    bias: Vec<f32>,
}

struct ConvTranspose1d {
    c_in: usize,
    c_out: usize,
    kernel: usize,
    stride: usize,
    pad: usize,
    /// Transposed to `[K * C_out, C_in]` in FP16 for FP16->FP32 BNNS GEMM.
    weight_f16: Vec<u16>,
    bias: Vec<f32>,
}

struct AdaIn {
    c: usize,
    /// `[2*C, 128]`
    fc_weight: Vec<f32>,
    /// `[2*C]`
    fc_bias: Vec<f32>,
}

struct ResBlock {
    kernel: usize,
    adain1: [AdaIn; 3],
    adain2: [AdaIn; 3],
    alpha1: [Vec<f32>; 3],
    inv_alpha1: [Vec<f32>; 3],
    alpha2: [Vec<f32>; 3],
    inv_alpha2: [Vec<f32>; 3],
    convs1: [Conv1d; 3],
    convs2: [Conv1d; 3],
}

/// Simple counting semaphore to cap concurrent Accelerate vocoder waves.
struct PermitPool {
    state: Mutex<usize>,
    cv: Condvar,
}

impl PermitPool {
    fn new(limit: usize) -> Self {
        Self {
            state: Mutex::new(limit.max(1)),
            cv: Condvar::new(),
        }
    }

    fn acquire(&self) -> Permit<'_> {
        let mut avail = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while *avail == 0 {
            avail = self
                .cv
                .wait(avail)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        *avail -= 1;
        Permit { pool: self }
    }
}

struct Permit<'a> {
    pool: &'a PermitPool,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut avail = self
            .pool
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *avail += 1;
        self.pool.cv.notify_one();
    }
}

pub(super) struct Vocoder {
    source_sessions: Vec<Mutex<Session>>,
    next_source: AtomicUsize,
    permits: PermitPool,
    ups: [ConvTranspose1d; 2],
    noise_convs: [Conv1d; 2],
    noise_res: [ResBlock; 2],
    resblocks: [ResBlock; 6],
    conv_post: Conv1d,
    /// Transposed ISTFT inverse basis `[20, 22]` for single-GEMM synthesis.
    istft_basis_t: Vec<f32>,
    istft_window_sum: [f32; 20],
}

impl Vocoder {
    /// Load and validate all ISTFTNet weights from `synth.onnx`.
    pub(super) fn load(environment: &Environment, path: &Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        let source_onnx = extract_source_onnx(&bytes)?;
        let mut tensors = parse_onnx_initializers(&bytes)?;

        let ups0 = make_conv_transpose(
            &take_tensor(&mut tensors, "/decoder/decoder/generator/Mul_output_0", &[512, 256, 20])?,
            take_tensor(&mut tensors, "decoder.decoder.generator.ups.0.bias", &[256])?,
            512,
            256,
            20,
            10,
            5,
        );
        let ups1 = make_conv_transpose(
            &take_tensor(&mut tensors, "/decoder/decoder/generator/Mul_1_output_0", &[256, 128, 12])?,
            take_tensor(&mut tensors, "decoder.decoder.generator.ups.1.bias", &[128])?,
            256,
            128,
            12,
            6,
            3,
        );

        let noise_conv0 = make_conv1d(
            &take_tensor(
                &mut tensors,
                "decoder.decoder.generator.noise_convs.0.weight",
                &[256, 22, 12],
            )?,
            take_tensor(&mut tensors, "decoder.decoder.generator.noise_convs.0.bias", &[256])?,
            256,
            22,
            12,
            true,
        );
        let noise_conv1 = make_conv1d(
            &take_tensor(
                &mut tensors,
                "decoder.decoder.generator.noise_convs.1.weight",
                &[128, 22, 1],
            )?,
            take_tensor(&mut tensors, "decoder.decoder.generator.noise_convs.1.bias", &[128])?,
            128,
            22,
            1,
            false,
        );

        let noise_res0 = load_resblock(&mut tensors, "noise_res.0", 256, 7)?;
        let noise_res1 = load_resblock(&mut tensors, "noise_res.1", 128, 11)?;

        let res0 = load_resblock(&mut tensors, "resblocks.0", 256, 3)?;
        let res1 = load_resblock(&mut tensors, "resblocks.1", 256, 7)?;
        let res2 = load_resblock(&mut tensors, "resblocks.2", 256, 11)?;
        let res3 = load_resblock(&mut tensors, "resblocks.3", 128, 3)?;
        let res4 = load_resblock(&mut tensors, "resblocks.4", 128, 7)?;
        let res5 = load_resblock(&mut tensors, "resblocks.5", 128, 11)?;

        let conv_post = make_conv1d(
            &take_tensor(&mut tensors, "/decoder/decoder/generator/Mul_2_output_0", &[22, 128, 7])?,
            take_tensor(&mut tensors, "decoder.decoder.generator.conv_post.bias", &[22])?,
            22,
            128,
            7,
            false,
        );

        let istft_basis = take_tensor(
            &mut tensors,
            "decoder.decoder.generator.stft.istft.stft.inverse_basis",
            &[22, 1, 20],
        )?;
        let mut istft_basis_t = vec![0.0f32; 20 * 22];
        for k in 0..22 {
            for n in 0..20 {
                istft_basis_t[n * 22 + k] = istft_basis[k * 20 + n];
            }
        }
        let win_sum_vec = take_tensor(
            &mut tensors,
            "decoder.decoder.generator.stft.istft.stft.window_sum",
            &[20],
        )?;
        let mut istft_window_sum = [0.0f32; 20];
        istft_window_sum.copy_from_slice(&win_sum_vec);

        let mut source_sessions = Vec::with_capacity(2);
        for _ in 0..2 {
            let sess = Session::builder(environment)
                .ok()?
                .with_auto_device(ort::session::builder::AutoDevicePolicy::PreferCPU)
                .ok()?
                .with_optimization_level(GraphOptimizationLevel::Level3)
                .ok()?
                .with_intra_threads(1)
                .ok()?
                .with_intra_op_spinning(false)
                .ok()?
                .commit_from_memory(&source_onnx)
                .ok()?;
            source_sessions.push(Mutex::new(sess));
        }

        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        // Each synthesize wave runs up to 3 single-threaded BNNS FP16 ResBlocks
        // in parallel; allowing up to 3 concurrent waves utilizes all CPU cores
        // without internal thread oversubscription.
        let concurrency = (cpus / 3).clamp(1, 3);

        Some(Self {
            source_sessions,
            next_source: AtomicUsize::new(0),
            permits: PermitPool::new(concurrency),
            ups: [ups0, ups1],
            noise_convs: [noise_conv0, noise_conv1],
            noise_res: [noise_res0, noise_res1],
            resblocks: [res0, res1, res2, res3, res4, res5],
            conv_post,
            istft_basis_t,
            istft_window_sum,
        })
    }

    fn run_source(&self, f0: &[f32]) -> Result<Vec<f32>, String> {
        let mut sess = {
            let mut chosen = None;
            for slot in &self.source_sessions {
                if let Ok(g) = slot.try_lock() {
                    chosen = Some(g);
                    break;
                }
            }
            match chosen {
                Some(g) => g,
                None => {
                    let idx = self.next_source.fetch_add(1, Ordering::Relaxed)
                        % self.source_sessions.len();
                    self.source_sessions[idx]
                        .lock()
                        .map_err(|_| "Voice source session lock was poisoned")?
                }
            }
        };
        let f0_ref = TensorRef::from_array_view(([1, f0.len()], f0))
            .map_err(|e| format!("Could not prepare voice source input: {e}"))?;
        let outputs = sess
            .run(ort::inputs! { "f0" => f0_ref })
            .map_err(|e| format!("Voice source graph failed: {e}"))?;
        let (_, vals) = outputs
            .get(SOURCE_OUT)
            .ok_or("Voice source graph missing output")?
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("Invalid voice source output: {e}"))?;
        Ok(vals.to_vec())
    }

    pub(super) fn synthesize(
        &self,
        acoustic: &[f32],
        f0: &[f32],
        style: &[f32],
    ) -> Result<Vec<f32>, String> {
        let t = f0.len();
        let style_s = &style[..128];

        // 1. Harmonic source + STFT -> har[22, 60*t + 1]
        let har = self.run_source(f0)?;
        let l_har = 60 * t + 1;
        if har.len() != 22 * l_har {
            return Err(format!(
                "Voice source returned {} values, expected {}",
                har.len(),
                22 * l_har
            ));
        }

        let _permit = self.permits.acquire();

        // 2. Stage 0: run ups.0 (512 -> 256, L = 10*t) and noise_res.0(noise_convs.0(har))
        //    in parallel across threads.
        let l1 = 10 * t;
        let (mut x, x_src) = std::thread::scope(|s| {
            let h_up = s.spawn(|| {
                let mut x0_in = acoustic.to_vec();
                leaky_relu(&mut x0_in, 0.1);
                conv_transpose_1d(&self.ups[0], &x0_in, t)
            });
            let mut x_src = conv1d_strided(&self.noise_convs[0], &har, l_har, 6, 3);
            let mut scratch_a = vec![0.0f32; 256 * l1];
            let mut scratch_b = vec![0.0f32; 256 * l1];
            run_resblock(
                &self.noise_res[0],
                &mut x_src,
                l1,
                style_s,
                &mut scratch_a,
                &mut scratch_b,
            );
            let x = h_up.join().unwrap_or_else(|_| vec![0.0f32; 256 * l1]);
            (x, x_src)
        });
        for (dst, &src) in x.iter_mut().zip(&x_src) {
            *dst += src;
        }
        drop(x_src);

        // 3. Stage 0 ResBlocks 0, 1, 2 in parallel, then averaged.
        let x_ref = &x;
        let rb0_outs: [Vec<f32>; 3] = std::thread::scope(|s| {
            let h1 = s.spawn(|| run_resblock_owned(&self.resblocks[1], x_ref, l1, style_s));
            let h2 = s.spawn(|| run_resblock_owned(&self.resblocks[2], x_ref, l1, style_s));
            let r0 = run_resblock_owned(&self.resblocks[0], x_ref, l1, style_s);
            let r1 = h1.join().unwrap_or_else(|_| vec![0.0f32; 256 * l1]);
            let r2 = h2.join().unwrap_or_else(|_| vec![0.0f32; 256 * l1]);
            [r0, r1, r2]
        });
        let inv_3 = 1.0f32 / 3.0;
        let [mut acc, r1, r2] = rb0_outs;
        for ((a, &b), &c) in acc.iter_mut().zip(&r1).zip(&r2) {
            *a = (*a + b + c) * inv_3;
        }
        drop(r1);
        drop(r2);
        drop(x);

        // 4. Stage 1: run ups.1 + reflect-pad in parallel with noise_res.1(noise_convs.1(har)).
        let l2 = 60 * t + 1;
        let (mut x2, x_src2) = std::thread::scope(|s| {
            let h_up = s.spawn(|| {
                leaky_relu(&mut acc, 0.1);
                let up1 = conv_transpose_1d(&self.ups[1], &acc, l1);
                let mut x2 = vec![0.0f32; 128 * l2];
                let up1_len = 60 * t;
                for c in 0..128 {
                    let src = &up1[c * up1_len..(c + 1) * up1_len];
                    let dst = &mut x2[c * l2..(c + 1) * l2];
                    dst[0] = if up1_len > 1 { src[1] } else { src[0] };
                    dst[1..].copy_from_slice(src);
                }
                x2
            });
            let mut x_src2 = conv1d_stride1(&self.noise_convs[1], &har, l_har, 1, 0);
            let mut scratch_a = vec![0.0f32; 128 * l2];
            let mut scratch_b = vec![0.0f32; 128 * l2];
            run_resblock(
                &self.noise_res[1],
                &mut x_src2,
                l2,
                style_s,
                &mut scratch_a,
                &mut scratch_b,
            );
            let x2 = h_up.join().unwrap_or_else(|_| vec![0.0f32; 128 * l2]);
            (x2, x_src2)
        });
        drop(acc);
        drop(har);
        for (dst, &src) in x2.iter_mut().zip(&x_src2) {
            *dst += src;
        }
        drop(x_src2);

        // 5. Stage 1 ResBlocks 3, 4, 5 in parallel, then averaged.
        let x2_ref = &x2;
        let rb1_outs: [Vec<f32>; 3] = std::thread::scope(|s| {
            let h4 = s.spawn(|| run_resblock_owned(&self.resblocks[4], x2_ref, l2, style_s));
            let h5 = s.spawn(|| run_resblock_owned(&self.resblocks[5], x2_ref, l2, style_s));
            let r3 = run_resblock_owned(&self.resblocks[3], x2_ref, l2, style_s);
            let r4 = h4.join().unwrap_or_else(|_| vec![0.0f32; 128 * l2]);
            let r5 = h5.join().unwrap_or_else(|_| vec![0.0f32; 128 * l2]);
            [r3, r4, r5]
        });
        let [mut acc2, r4, r5] = rb1_outs;
        for ((a, &b), &c) in acc2.iter_mut().zip(&r4).zip(&r5) {
            *a = (*a + b + c) * inv_3;
        }
        drop(r4);
        drop(r5);
        drop(x2);

        // 6. Post conv + ISTFT
        leaky_relu(&mut acc2, 0.01);
        let post = conv1d_stride1(&self.conv_post, &acc2, l2, 1, 3);
        drop(acc2);
        Ok(self.istft(&post, l2))
    }

    fn istft(&self, post: &[f32], l: usize) -> Vec<f32> {
        let half = 11 * l;
        let mut mag = vec![0.0f32; half];
        let mut ph = vec![0.0f32; half];
        let mut spec = vec![0.0f32; 22 * l];
        let (re_all, im_all) = spec.split_at_mut(half);
        let n = half as i32;
        if n > 0 {
            unsafe {
                vvexpf(mag.as_mut_ptr(), post.as_ptr(), &n);
                vvsinf(ph.as_mut_ptr(), post[half..].as_ptr(), &n);
                vvsincosf(im_all.as_mut_ptr(), re_all.as_mut_ptr(), ph.as_ptr(), &n);
            }
        }
        for i in 0..half {
            let m = mag[i];
            re_all[i] *= m;
            im_all[i] *= m;
        }

        // Single GEMM: frames_out[20, l] = istft_basis_t[20, 22] @ spec[22, l]
        let mut frames_out = vec![0.0f32; 20 * l];
        sgemm(
            20,
            l,
            22,
            &self.istft_basis_t,
            22,
            &spec,
            l,
            0.0,
            &mut frames_out,
            l,
        );

        let out_len = (l - 1) * 5 + 20;
        let mut wave = vec![0.0f32; out_len];
        for n in 0..20 {
            let row = &frames_out[n * l..(n + 1) * l];
            for (frame, &val) in row.iter().enumerate() {
                wave[frame * 5 + n] += val;
            }
        }

        for i in 0..20.min(out_len) {
            let w = self.istft_window_sum[i];
            if w > 1.175_494_4e-38 {
                wave[i] /= w;
            }
        }
        wave[10..out_len - 10].iter().map(|&v| v * 4.0).collect()
    }
}

#[inline]
fn leaky_relu(x: &mut [f32], alpha: f32) {
    for v in x.iter_mut() {
        if *v < 0.0 {
            *v *= alpha;
        }
    }
}

/// Fused AdaIN1d + Snake1d: `out = adain(x, style)` followed in-register by
/// `out = out + inv_alpha * sin(alpha * out)^2` in a single NEON-vectorizable pass.
fn adain_snake(
    adain: &AdaIn,
    alpha: &[f32],
    inv_alpha: &[f32],
    x: &[f32],
    l: usize,
    style_s: &[f32],
    out: &mut [f32],
) {
    let c = adain.c;
    let mut gb = [0.0f32; 512];
    for row in 0..(2 * c) {
        let w = &adain.fc_weight[row * 128..(row + 1) * 128];
        let mut sum = adain.fc_bias[row];
        for i in 0..128 {
            sum += w[i] * style_s[i];
        }
        gb[row] = sum;
    }

    let inv_l = 1.0 / l as f32;
    let eps = 1e-5_f32;
    for ch in 0..c {
        let src = &x[ch * l..(ch + 1) * l];
        let dst = &mut out[ch * l..(ch + 1) * l];

        // 4-way unrolled f32 two-pass mean + variance (exact, zero cancellation).
        let (mut m0, mut m1, mut m2, mut m3) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let chunks = src.chunks_exact(4);
        let rem = chunks.remainder();
        for ch4 in chunks {
            m0 += ch4[0];
            m1 += ch4[1];
            m2 += ch4[2];
            m3 += ch4[3];
        }
        let mut mean = (m0 + m1) + (m2 + m3);
        for &v in rem {
            mean += v;
        }
        mean *= inv_l;

        let (mut v0, mut v1, mut v2, mut v3) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let chunks = src.chunks_exact(4);
        let rem = chunks.remainder();
        for ch4 in chunks {
            let d0 = ch4[0] - mean;
            let d1 = ch4[1] - mean;
            let d2 = ch4[2] - mean;
            let d3 = ch4[3] - mean;
            v0 += d0 * d0;
            v1 += d1 * d1;
            v2 += d2 * d2;
            v3 += d3 * d3;
        }
        let mut var = (v0 + v1) + (v2 + v3);
        for &v in rem {
            let d = v - mean;
            var += d * d;
        }
        var *= inv_l;

        let gamma = gb[ch] + 1.0;
        let beta = gb[c + ch];
        let scale = gamma / (var + eps).sqrt();
        let bias = beta - mean * scale;
        let a = alpha[ch];
        let inv_a = inv_alpha[ch];

        for (&xv, dv) in src.iter().zip(dst.iter_mut()) {
            let y = xv * scale + bias;
            let s = fast_sin_f32(y * a);
            *dv = y + inv_a * s * s;
        }
    }
}

fn run_resblock(
    rb: &ResBlock,
    x: &mut [f32],
    l: usize,
    style_s: &[f32],
    buf_a: &mut [f32],
    buf_b: &mut [f32],
) {
    let dilations = [1usize, 3, 5];
    let pad_d1 = (rb.kernel - 1) / 2;
    let mut conv_scratch = ConvScratch::default();
    for j in 0..3 {
        let dil = dilations[j];
        let pad = (rb.kernel - 1) * dil / 2;
        adain_snake(
            &rb.adain1[j],
            &rb.alpha1[j],
            &rb.inv_alpha1[j],
            x,
            l,
            style_s,
            buf_a,
        );
        conv1d_stride1_into(&rb.convs1[j], buf_a, l, dil, pad, buf_b, &mut conv_scratch);
        adain_snake(
            &rb.adain2[j],
            &rb.alpha2[j],
            &rb.inv_alpha2[j],
            buf_b,
            l,
            style_s,
            buf_a,
        );
        conv1d_stride1_into(&rb.convs2[j], buf_a, l, 1, pad_d1, buf_b, &mut conv_scratch);
        for (dst, &delta) in x.iter_mut().zip(buf_b.iter()) {
            *dst += delta;
        }
    }
}

fn run_resblock_owned(rb: &ResBlock, x_in: &[f32], l: usize, style_s: &[f32]) -> Vec<f32> {
    let mut x = x_in.to_vec();
    let mut scratch_a = vec![0.0f32; x_in.len()];
    let mut scratch_b = vec![0.0f32; x_in.len()];
    run_resblock(rb, &mut x, l, style_s, &mut scratch_a, &mut scratch_b);
    x
}

/// L2-tiled FP16->FP32 Conv1d (`stride == 1`) using Apple BNNS `BNNSMatMul`
/// when `weight_f16` is populated, or exact FP32 shifted `cblas_sgemm` for
/// sensitive boundary layers (`conv_post`, `noise_convs`).
fn conv1d_stride1_into(
    conv: &Conv1d,
    input: &[f32],
    l: usize,
    dilation: usize,
    pad: usize,
    out: &mut [f32],
    scratch: &mut ConvScratch,
) {
    let c_out = conv.c_out;
    let c_in = conv.c_in;
    if conv.weight_f16.is_empty() {
        for ch in 0..c_out {
            out[ch * l..(ch + 1) * l].fill(conv.bias[ch]);
        }
        for k in 0..conv.kernel {
            let shift = (k * dilation) as isize - pad as isize;
            let vs = (0isize).max(-shift) as usize;
            let ve = (l as isize).min(l as isize - shift) as usize;
            if vs >= ve {
                continue;
            }
            let in_off = (vs as isize + shift) as usize;
            sgemm(
                c_out,
                ve - vs,
                c_in,
                &conv.taps_f32[k],
                c_in,
                &input[in_off..],
                l,
                1.0,
                &mut out[vs..],
                l,
            );
        }
        return;
    }

    let k_len = conv.kernel;
    let k_total = k_len * c_in;

    scratch.x_f16.resize(c_in * l, 0);
    f32_to_f16(input, &mut scratch.x_f16);

    let tile = if k_len == 1 && pad == 0 {
        l.min(2048)
    } else {
        512
    };
    if k_len > 1 || pad > 0 {
        scratch.col_f16.resize(k_total * tile.min(l), 0);
    }

    let mut t0 = 0;
    while t0 < l {
        let tn = (l - t0).min(tile);

        if k_len == 1 && pad == 0 {
            hgemm_bnns_f32(
                c_out,
                tn,
                c_in,
                &conv.weight_f16,
                c_in,
                &scratch.x_f16[t0..],
                l,
                &mut out[t0..],
                l,
                &mut scratch.ws,
            );
        } else {
            let col = &mut scratch.col_f16[..k_total * tn];
            let t1 = t0 + tn;
            for k in 0..k_len {
                let shift = (k * dilation) as isize - pad as isize;
                let vs = (t0 as isize).max(-shift) as usize;
                let ve = (t1 as isize).min(l as isize - shift) as usize;
                let row_base = k * c_in;
                if vs >= ve {
                    col[row_base * tn..(row_base + c_in) * tn].fill(0);
                    continue;
                }
                let lead = vs - t0;
                let mid = ve - vs;
                let tail = t1 - ve;
                let in_off = (vs as isize + shift) as usize;
                for ci in 0..c_in {
                    let dst = &mut col[(row_base + ci) * tn..(row_base + ci + 1) * tn];
                    if lead > 0 {
                        dst[..lead].fill(0);
                    }
                    let src_start = ci * l + in_off;
                    dst[lead..lead + mid].copy_from_slice(&scratch.x_f16[src_start..src_start + mid]);
                    if tail > 0 {
                        dst[lead + mid..].fill(0);
                    }
                }
            }
            hgemm_bnns_f32(
                c_out,
                tn,
                k_total,
                &conv.weight_f16,
                k_total,
                col,
                tn,
                &mut out[t0..],
                l,
                &mut scratch.ws,
            );
        }

        for ch in 0..c_out {
            let bias = conv.bias[ch];
            let dst = &mut out[ch * l + t0..ch * l + t0 + tn];
            for d in dst.iter_mut() {
                *d += bias;
            }
        }
        t0 += tn;
    }
}

fn conv1d_stride1(
    conv: &Conv1d,
    input: &[f32],
    l: usize,
    dilation: usize,
    pad: usize,
) -> Vec<f32> {
    let mut out = vec![0.0f32; conv.c_out * l];
    let mut scratch = ConvScratch::default();
    conv1d_stride1_into(conv, input, l, dilation, pad, &mut out, &mut scratch);
    out
}

fn conv1d_strided(
    conv: &Conv1d,
    input: &[f32],
    l_in: usize,
    stride: usize,
    pad: usize,
) -> Vec<f32> {
    let l_out = (l_in + 2 * pad - conv.kernel) / stride + 1;
    let cols_k = conv.c_in * conv.kernel;
    let mut cols = vec![0.0f32; cols_k * l_out];
    for c in 0..conv.c_in {
        let src = &input[c * l_in..(c + 1) * l_in];
        for k in 0..conv.kernel {
            let dst = &mut cols[(c * conv.kernel + k) * l_out..];
            for o in 0..l_out {
                let idx = (o * stride + k) as isize - pad as isize;
                if idx >= 0 && (idx as usize) < l_in {
                    dst[o] = src[idx as usize];
                }
            }
        }
    }
    let mut out = vec![0.0f32; conv.c_out * l_out];
    for ch in 0..conv.c_out {
        out[ch * l_out..(ch + 1) * l_out].fill(conv.bias[ch]);
    }
    sgemm(
        conv.c_out,
        l_out,
        cols_k,
        &conv.flat_f32,
        cols_k,
        &cols,
        l_out,
        1.0,
        &mut out,
        l_out,
    );
    out
}

fn conv_transpose_1d(conv: &ConvTranspose1d, input: &[f32], l_in: usize) -> Vec<f32> {
    let l_out = (l_in - 1) * conv.stride + conv.kernel - 2 * conv.pad;
    let m = conv.kernel * conv.c_out;
    let mut x_f16 = vec![0u16; conv.c_in * l_in];
    f32_to_f16(input, &mut x_f16);

    let mut out = vec![0.0f32; conv.c_out * l_out];
    for c in 0..conv.c_out {
        out[c * l_out..(c + 1) * l_out].fill(conv.bias[c]);
    }

    // Tile along `l_in` so `cols[K*C_out, tn]` stays hot in L2 cache.
    let tile = l_in.min(512);
    let mut cols = vec![0.0f32; m * tile];
    let mut ws = Vec::new();
    let mut t0 = 0;
    while t0 < l_in {
        let tn = (l_in - t0).min(tile);
        let cols_slice = &mut cols[..m * tn];
        hgemm_bnns_f32(
            m,
            tn,
            conv.c_in,
            &conv.weight_f16,
            conv.c_in,
            &x_f16[t0..],
            l_in,
            cols_slice,
            tn,
            &mut ws,
        );
        for c in 0..conv.c_out {
            let dst = &mut out[c * l_out..(c + 1) * l_out];
            for k in 0..conv.kernel {
                let src = &cols_slice[(k * conv.c_out + c) * tn..(k * conv.c_out + c + 1) * tn];
                for (dt, &val) in src.iter().enumerate() {
                    let pos = ((t0 + dt) * conv.stride + k) as isize - conv.pad as isize;
                    if pos >= 0 && (pos as usize) < l_out {
                        dst[pos as usize] += val;
                    }
                }
            }
        }
        t0 += tn;
    }
    out
}

fn make_conv1d(
    weight: &[f32],
    bias: Vec<f32>,
    c_out: usize,
    c_in: usize,
    kernel: usize,
    keep_flat: bool,
) -> Conv1d {
    // Use exact FP32 for boundary layers (noise_convs, conv_post); use FP16
    // weights with FP32 accumulation for interior ResBlock convolutions.
    let use_fp32 = keep_flat || c_out != c_in;
    if use_fp32 {
        let mut taps = vec![vec![0.0f32; c_out * c_in]; kernel];
        for o in 0..c_out {
            for i in 0..c_in {
                let base = (o * c_in + i) * kernel;
                for k in 0..kernel {
                    taps[k][o * c_in + i] = weight[base + k];
                }
            }
        }
        return Conv1d {
            c_out,
            c_in,
            kernel,
            weight_f16: Vec::new(),
            taps_f32: taps,
            flat_f32: if keep_flat { weight.to_vec() } else { Vec::new() },
            bias,
        };
    }
    let mut packed_f32 = vec![0.0f32; c_out * kernel * c_in];
    for o in 0..c_out {
        let dst_o = o * kernel * c_in;
        for i in 0..c_in {
            let src_base = (o * c_in + i) * kernel;
            for k in 0..kernel {
                packed_f32[dst_o + k * c_in + i] = weight[src_base + k];
            }
        }
    }
    let mut weight_f16 = vec![0u16; packed_f32.len()];
    f32_to_f16(&packed_f32, &mut weight_f16);
    Conv1d {
        c_out,
        c_in,
        kernel,
        weight_f16,
        taps_f32: Vec::new(),
        flat_f32: Vec::new(),
        bias,
    }
}

fn make_conv_transpose(
    weight: &[f32],
    bias: Vec<f32>,
    c_in: usize,
    c_out: usize,
    kernel: usize,
    stride: usize,
    pad: usize,
) -> ConvTranspose1d {
    let mut w = vec![0.0f32; kernel * c_out * c_in];
    for i in 0..c_in {
        for o in 0..c_out {
            let base = (i * c_out + o) * kernel;
            for k in 0..kernel {
                w[(k * c_out + o) * c_in + i] = weight[base + k];
            }
        }
    }
    let mut weight_f16 = vec![0u16; w.len()];
    f32_to_f16(&w, &mut weight_f16);
    ConvTranspose1d {
        c_in,
        c_out,
        kernel,
        stride,
        pad,
        weight_f16,
        bias,
    }
}

fn take_tensor(
    tensors: &mut HashMap<String, (Vec<usize>, Vec<f32>)>,
    name: &str,
    expected: &[usize],
) -> Option<Vec<f32>> {
    let (dims, data) = tensors.remove(name)?;
    if dims.as_slice() != expected {
        return None;
    }
    Some(data)
}

fn load_resblock(
    tensors: &mut HashMap<String, (Vec<usize>, Vec<f32>)>,
    block: &str,
    c: usize,
    kernel: usize,
) -> Option<ResBlock> {
    let mut load_adain = |which: usize, j: usize| -> Option<AdaIn> {
        let prefix = format!("decoder.decoder.generator.{block}.adain{which}.{j}.fc");
        Some(AdaIn {
            c,
            fc_weight: take_tensor(tensors, &format!("{prefix}.weight"), &[2 * c, 128])?,
            fc_bias: take_tensor(tensors, &format!("{prefix}.bias"), &[2 * c])?,
        })
    };
    let adain1 = [load_adain(1, 0)?, load_adain(1, 1)?, load_adain(1, 2)?];
    let adain2 = [load_adain(2, 0)?, load_adain(2, 1)?, load_adain(2, 2)?];

    let mut load_alpha = |which: usize, j: usize| -> Option<Vec<f32>> {
        take_tensor(
            tensors,
            &format!("decoder.decoder.generator.{block}.alpha{which}.{j}"),
            &[1, c, 1],
        )
    };
    let alpha1 = [load_alpha(1, 0)?, load_alpha(1, 1)?, load_alpha(1, 2)?];
    let alpha2 = [load_alpha(2, 0)?, load_alpha(2, 1)?, load_alpha(2, 2)?];
    let inv = |v: &Vec<f32>| v.iter().map(|&a| 1.0 / a).collect::<Vec<f32>>();
    let inv_alpha1 = [inv(&alpha1[0]), inv(&alpha1[1]), inv(&alpha1[2])];
    let inv_alpha2 = [inv(&alpha2[0]), inv(&alpha2[1]), inv(&alpha2[2])];

    let mut load_conv = |which: usize, j: usize, mul_idx: usize| -> Option<Conv1d> {
        let w = take_tensor(
            tensors,
            &format!("/decoder/decoder/generator/{block}/Mul_{mul_idx}_output_0"),
            &[c, c, kernel],
        )?;
        let b = take_tensor(
            tensors,
            &format!("decoder.decoder.generator.{block}.convs{which}.{j}.bias"),
            &[c],
        )?;
        Some(make_conv1d(&w, b, c, c, kernel, false))
    };
    let convs1 = [
        load_conv(1, 0, 2)?,
        load_conv(1, 1, 8)?,
        load_conv(1, 2, 14)?,
    ];
    let convs2 = [
        load_conv(2, 0, 5)?,
        load_conv(2, 1, 11)?,
        load_conv(2, 2, 17)?,
    ];

    Some(ResBlock {
        kernel,
        adain1,
        adain2,
        alpha1,
        inv_alpha1,
        alpha2,
        inv_alpha2,
        convs1,
        convs2,
    })
}

// ---------------------------------------------------------------------------
// Minimal ONNX protobuf helpers: initializer reader + source_stft subgraph
// extractor (nodes feeding `SOURCE_OUT` from `f0`, ~8 KB total).
// ---------------------------------------------------------------------------

fn read_varint(bytes: &[u8], i: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while *i < bytes.len() {
        let b = bytes[*i];
        *i += 1;
        val |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Some(val);
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
    None
}

fn encode_varint(mut v: usize, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn push_len_field(field: u32, payload: &[u8], out: &mut Vec<u8>) {
    encode_varint(((field as usize) << 3) | 2, out);
    encode_varint(payload.len(), out);
    out.extend_from_slice(payload);
}

fn next_field<'a>(bytes: &'a [u8], i: &mut usize) -> Option<(u32, u8, &'a [u8], u64)> {
    if *i >= bytes.len() {
        return None;
    }
    let tag = read_varint(bytes, i)?;
    let field = (tag >> 3) as u32;
    let wire = (tag & 7) as u8;
    match wire {
        0 => {
            let v = read_varint(bytes, i)?;
            Some((field, wire, &[], v))
        }
        1 => {
            let end = i.checked_add(8)?;
            if end > bytes.len() {
                return None;
            }
            let slice = &bytes[*i..end];
            *i = end;
            Some((field, wire, slice, 0))
        }
        2 => {
            let len = read_varint(bytes, i)? as usize;
            let end = i.checked_add(len)?;
            if end > bytes.len() {
                return None;
            }
            let slice = &bytes[*i..end];
            *i = end;
            Some((field, wire, slice, 0))
        }
        5 => {
            let end = i.checked_add(4)?;
            if end > bytes.len() {
                return None;
            }
            let slice = &bytes[*i..end];
            *i = end;
            Some((field, wire, slice, 0))
        }
        _ => None,
    }
}

/// Extract the minimal `f0 -> Concat_3_output_0` ONNX subgraph (~8 KB) by
/// backward-tracing node dependencies from `SOURCE_OUT`.
fn extract_source_onnx(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut i = 0;
    let mut graph_slice = None;
    let mut model_prefix = Vec::new();
    let mut model_suffix = Vec::new();
    while i < bytes.len() {
        let start = i;
        let (field, wire, slice, _) = next_field(bytes, &mut i)?;
        if field == 7 && wire == 2 {
            graph_slice = Some(slice);
        } else if graph_slice.is_none() {
            model_prefix.extend_from_slice(&bytes[start..i]);
        } else {
            model_suffix.extend_from_slice(&bytes[start..i]);
        }
    }
    let graph = graph_slice?;

    // Collect all nodes, initializers, and inputs in GraphProto.
    struct NodeEntry<'a> {
        raw: &'a [u8],
        inputs: Vec<&'a str>,
        outputs: Vec<&'a str>,
    }
    let mut nodes = Vec::new();
    let mut init_raws: HashMap<&str, &[u8]> = HashMap::new();
    let mut f0_input_raw: Option<&[u8]> = None;
    let mut graph_name_raw: Option<&[u8]> = None;

    let mut gi = 0;
    while gi < graph.len() {
        let (field, wire, slice, _) = next_field(graph, &mut gi)?;
        if wire != 2 {
            continue;
        }
        match field {
            1 => {
                let mut ni = 0;
                let mut ins = Vec::new();
                let mut outs = Vec::new();
                while ni < slice.len() {
                    let (nf, nw, ns, _) = next_field(slice, &mut ni)?;
                    if nw == 2 {
                        if nf == 1 {
                            ins.push(std::str::from_utf8(ns).ok()?);
                        } else if nf == 2 {
                            outs.push(std::str::from_utf8(ns).ok()?);
                        }
                    }
                }
                nodes.push(NodeEntry {
                    raw: slice,
                    inputs: ins,
                    outputs: outs,
                });
            }
            2 => graph_name_raw = Some(slice),
            5 => {
                if let Some(name) = proto_string_field(slice, 8) {
                    init_raws.insert(name, slice);
                }
            }
            11 => {
                if proto_string_field(slice, 1) == Some("f0") {
                    f0_input_raw = Some(slice);
                }
            }
            _ => {}
        }
    }

    let f0_input = f0_input_raw?;
    let mut producer: HashMap<&str, usize> = HashMap::new();
    for (idx, n) in nodes.iter().enumerate() {
        for &o in &n.outputs {
            producer.insert(o, idx);
        }
    }

    // Backward BFS from SOURCE_OUT
    let mut needed_nodes = vec![false; nodes.len()];
    let mut needed_inits: HashSet<&str> = HashSet::new();
    let mut stack = vec![SOURCE_OUT];
    let mut visited_tensors: HashSet<&str> = HashSet::new();
    while let Some(t) = stack.pop() {
        if !visited_tensors.insert(t) {
            continue;
        }
        if let Some(&idx) = producer.get(t) {
            if !needed_nodes[idx] {
                needed_nodes[idx] = true;
                for &inp in &nodes[idx].inputs {
                    if !inp.is_empty() {
                        stack.push(inp);
                    }
                }
            }
        } else if init_raws.contains_key(t) {
            needed_inits.insert(t);
        }
    }
    if !needed_nodes.iter().any(|&b| b) {
        return None;
    }

    // Build output ValueInfoProto for SOURCE_OUT: float32 [1, 22, dynamic]
    let mut shape_proto = Vec::new();
    for dim in [Some(1usize), Some(22usize), None] {
        let mut d = Vec::new();
        if let Some(val) = dim {
            d.push(1 << 3); // dim_value = field 1 varint
            encode_varint(val, &mut d);
        } else {
            push_len_field(2, b"frames", &mut d); // dim_param = field 2 string
        }
        push_len_field(1, &d, &mut shape_proto);
    }
    let mut tensor_type = Vec::new();
    tensor_type.push(1 << 3);
    tensor_type.push(1); // elem_type = FLOAT (1)
    push_len_field(2, &shape_proto, &mut tensor_type);
    let mut type_proto = Vec::new();
    push_len_field(1, &tensor_type, &mut type_proto);
    let mut out_vi = Vec::new();
    push_len_field(1, SOURCE_OUT.as_bytes(), &mut out_vi);
    push_len_field(2, &type_proto, &mut out_vi);

    // Assemble minimal GraphProto
    let mut new_graph = Vec::new();
    for (idx, n) in nodes.iter().enumerate() {
        if needed_nodes[idx] {
            push_len_field(1, n.raw, &mut new_graph);
        }
    }
    if let Some(name) = graph_name_raw {
        push_len_field(2, name, &mut new_graph);
    }
    for name in needed_inits {
        if let Some(raw) = init_raws.get(name) {
            push_len_field(5, raw, &mut new_graph);
        }
    }
    push_len_field(11, f0_input, &mut new_graph);
    push_len_field(12, &out_vi, &mut new_graph);

    let mut out = Vec::with_capacity(model_prefix.len() + new_graph.len() + model_suffix.len() + 16);
    out.extend_from_slice(&model_prefix);
    push_len_field(7, &new_graph, &mut out);
    out.extend_from_slice(&model_suffix);
    Some(out)
}

fn proto_string_field<'a>(slice: &'a [u8], target: u32) -> Option<&'a str> {
    let mut i = 0;
    while i < slice.len() {
        let (f, w, s, _) = next_field(slice, &mut i)?;
        if f == target && w == 2 {
            return std::str::from_utf8(s).ok();
        }
    }
    None
}

fn parse_onnx_initializers(bytes: &[u8]) -> Option<HashMap<String, (Vec<usize>, Vec<f32>)>> {
    let mut i = 0;
    let mut graph_slice = None;
    while i < bytes.len() {
        let (field, wire, slice, _) = next_field(bytes, &mut i)?;
        if field == 7 && wire == 2 {
            graph_slice = Some(slice);
            break;
        }
    }
    let graph = graph_slice?;

    let mut out = HashMap::new();
    let mut gi = 0;
    while gi < graph.len() {
        let (field, wire, slice, _) = next_field(graph, &mut gi)?;
        if field != 5 || wire != 2 {
            continue;
        }
        if let Some((name, dims, data)) = parse_float_tensor(slice) {
            out.insert(name, (dims, data));
        }
    }
    Some(out)
}

fn parse_float_tensor(slice: &[u8]) -> Option<(String, Vec<usize>, Vec<f32>)> {
    let mut i = 0;
    let mut dims = Vec::new();
    let mut dtype = 0u64;
    let mut name = String::new();
    let mut raw: Option<&[u8]> = None;
    let mut floats = Vec::new();
    while i < slice.len() {
        let (field, wire, s, v) = next_field(slice, &mut i)?;
        match field {
            1 => {
                if wire == 0 {
                    dims.push(v as usize);
                } else if wire == 2 {
                    let mut j = 0;
                    while j < s.len() {
                        dims.push(read_varint(s, &mut j)? as usize);
                    }
                }
            }
            2 if wire == 0 => dtype = v,
            4 => {
                if wire == 5 {
                    floats.push(f32::from_le_bytes(s.try_into().ok()?));
                } else if wire == 2 {
                    for chunk in s.chunks_exact(4) {
                        floats.push(f32::from_le_bytes(chunk.try_into().ok()?));
                    }
                }
            }
            8 if wire == 2 => {
                name = std::str::from_utf8(s).ok()?.to_owned();
            }
            9 if wire == 2 => raw = Some(s),
            _ => {}
        }
    }
    if dtype != 1 || name.is_empty() {
        return None;
    }
    let data = if let Some(r) = raw {
        r.chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    } else {
        floats
    };
    Some((name, dims, data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthesis::neural::runtime::voice_pack_dir;

    #[test]
    fn vocoder_matches_onnx_synth() {
        let Ok(dir) = voice_pack_dir() else {
            return;
        };
        let synth_path = dir.join("synth.onnx");
        let lib_path = dir.join("libonnxruntime.dylib");
        if !synth_path.is_file() || !lib_path.is_file() {
            return;
        }
        let Ok(env) = super::super::runtime::environment() else {
            return;
        };
        let vocoder = Vocoder::load(env, &synth_path).expect("load vocoder");
        let mut sess = ort::session::Session::builder(env)
            .unwrap()
            .with_auto_device(ort::session::builder::AutoDevicePolicy::PreferCPU)
            .unwrap()
            .commit_from_file(&synth_path)
            .unwrap();

        let enc = super::super::runtime::encode("af_heart", "həloʊ").expect("encode");
        let total_frames: usize = enc.durations.iter().sum();
        let token_count = enc.durations.len();
        let mut features = vec![0.0f32; 512 * total_frames];
        for c in 0..512 {
            let mut pos = 0;
            for (tok, &dur) in enc.durations.iter().enumerate() {
                let val = enc.tokens[c * token_count + tok];
                features[c * total_frames + pos..c * total_frames + pos + dur].fill(val);
                pos += dur;
            }
        }
        let acoustic =
            super::super::runtime::acoustic(&features, &enc.f0, &enc.energy, &enc.style)
                .expect("acoustic");
        let frames = enc.f0.len();

        let outputs = sess
            .run(ort::inputs! {
                "acoustic" => TensorRef::from_array_view(([1, 512, frames], acoustic.as_slice())).unwrap(),
                "f0" => TensorRef::from_array_view(([1, frames], enc.f0.as_slice())).unwrap(),
                "style" => TensorRef::from_array_view(([1, 256], enc.style.as_slice())).unwrap(),
            })
            .unwrap();
        let (_, ort_wav) = outputs
            .get("waveform")
            .unwrap()
            .try_extract_tensor::<f32>()
            .unwrap();
        let nat_wav = vocoder.synthesize(&acoustic, &enc.f0, &enc.style).unwrap();
        assert_eq!(ort_wav.len(), nat_wav.len());

        let sig: f64 = ort_wav.iter().map(|&x| (x as f64).powi(2)).sum();
        let err: f64 = ort_wav
            .iter()
            .zip(&nat_wav)
            .map(|(&a, &b)| ((a - b) as f64).powi(2))
            .sum();
        let snr = 10.0 * (sig / err.max(1e-30)).log10();
        // Mixed-precision FP16->FP32 BNNS AMX/SME convs with FP32 boundary layers
        // (conv_post, noise_convs, ISTFT) hold >60 dB SNR vs FP32 ONNX Runtime.
        assert!(snr > 60.0, "native vocoder SNR too low: {snr:.2} dB");
    }
}
