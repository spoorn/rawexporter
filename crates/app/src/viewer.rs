//! The single-photo viewer.

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the viewer UI consumes the model in step 3")
)]
mod state;
