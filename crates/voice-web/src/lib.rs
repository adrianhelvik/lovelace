//! A small C interface, so an audio worklet can load the voice with nothing
//! but `WebAssembly.instantiate`. The page keeps one instance to turn words
//! into movements. The worklet has another that plays them.
//!
//! Memory passes through [`reserve`]. A call that makes data leaves it in a
//! shared buffer, at [`result`] and [`result_bytes`].

use std::cell::RefCell;

use lovelace_voice::live::{Line, Person, Player};
use lovelace_voice::{Colour, Voice};

thread_local! {
    static INPUT: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Room for `bytes` of input to the next call, aligned for numbers.
#[no_mangle]
pub extern "C" fn reserve(bytes: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|input| {
        input.clear();
        input.resize(bytes.div_ceil(4), 0);
        input.as_mut_ptr().cast()
    })
}

fn bytes<R>(length: usize, with: impl FnOnce(&[u8]) -> R) -> R {
    INPUT.with_borrow(|input| {
        let length = length.min(input.len() * 4);
        // SAFETY: the vector owns at least this many initialised bytes.
        with(unsafe { std::slice::from_raw_parts(input.as_ptr().cast(), length) })
    })
}

fn floats<R>(length: usize, with: impl FnOnce(&[f32]) -> R) -> R {
    INPUT.with_borrow(|input| {
        // SAFETY: u32 and f32 share size and alignment, and any bits are valid.
        with(unsafe {
            std::slice::from_raw_parts(input.as_ptr().cast(), length.min(input.len()))
        })
    })
}

fn answer(data: Vec<u8>) {
    OUTPUT.with_borrow_mut(|output| *output = data);
}

fn answer_floats(data: &[f32]) {
    answer(data.iter().flat_map(|x| x.to_le_bytes()).collect());
}

#[no_mangle]
pub extern "C" fn result() -> *const u8 {
    OUTPUT.with_borrow(|output| output.as_ptr())
}

#[no_mangle]
pub extern "C" fn result_bytes() -> usize {
    OUTPUT.with_borrow(Vec::len)
}

/// Read a voice file from the input. Null if it is damaged.
#[no_mangle]
pub extern "C" fn voice_open(length: usize) -> *mut Voice {
    match bytes(length, Voice::read) {
        Ok(voice) => Box::into_raw(Box::new(voice)),
        Err(_) => std::ptr::null_mut(),
    }
}

/// # Safety
/// `voice` must come from [`voice_open`] and not be closed yet.
#[no_mangle]
pub unsafe extern "C" fn voice_close(voice: *mut Voice) {
    drop(Box::from_raw(voice));
}

/// What a player must know about this person.
///
/// # Safety
/// `voice` must come from [`voice_open`].
#[no_mangle]
pub unsafe extern "C" fn voice_person(voice: *const Voice) {
    answer_floats(&Person::new(&*voice).to_floats());
}

/// Turn the text in the input into movements.
///
/// # Safety
/// `voice` must come from [`voice_open`].
#[no_mangle]
pub unsafe extern "C" fn voice_line(voice: *const Voice, length: usize) {
    let voice = &*voice;
    let sounds = bytes(length, |text| voice.read_text(&String::from_utf8_lossy(text)));
    answer_floats(&Line::new(voice, &sounds).to_floats());
}

/// The syllables of the text in the input, in IPA, one on each line.
///
/// # Safety
/// `voice` must come from [`voice_open`].
#[no_mangle]
pub unsafe extern "C" fn voice_syllables(voice: *const Voice, length: usize) {
    let voice = &*voice;
    let sounds = bytes(length, |text| voice.read_text(&String::from_utf8_lossy(text)));
    let line = Line::new(voice, &sounds);
    let labels: Vec<String> = line
        .sung
        .beats
        .iter()
        .map(|beat| voice.ipa(&sounds[beat.first..beat.last.min(sounds.len())]))
        .collect();
    answer(labels.join("\n").into_bytes());
}

/// What is wrong with the text in the input, or nothing.
#[no_mangle]
pub extern "C" fn voice_check(length: usize) {
    let fault = bytes(length, |text| lovelace_voice::check(&String::from_utf8_lossy(text)).err());
    answer(fault.unwrap_or_default().into_bytes());
}

/// A player for the person in the input. Null if the data is damaged.
#[no_mangle]
pub extern "C" fn player_new(length: usize) -> *mut Player {
    match floats(length, Person::from_floats) {
        Some(person) => Box::into_raw(Box::new(Player::with(person))),
        None => std::ptr::null_mut(),
    }
}

/// # Safety
/// `player` must come from [`player_new`] and not be closed yet.
#[no_mangle]
pub unsafe extern "C" fn player_close(player: *mut Player) {
    drop(Box::from_raw(player));
}

/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_load(player: *mut Player, length: usize) -> bool {
    match floats(length, Line::from_floats) {
        Some(line) => {
            (*player).load(line);
            true
        }
        None => false,
    }
}

/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_speak(player: *mut Player, looped: bool) {
    (*player).speak(looped);
}

/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_stop(player: *mut Player) {
    (*player).stop();
}

/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_note_on(player: *mut Player, hz: f32) {
    (*player).note_on(hz);
}

/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_slide(player: *mut Player, hz: f32) {
    (*player).slide(hz);
}

/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_note_off(player: *mut Player) {
    (*player).note_off();
}

/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_mouth(player: *mut Player, x: f32, y: f32) {
    (*player).mouth(x, y);
}

/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_seek(player: *mut Player, beat: usize) {
    (*player).seek(beat);
}

/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_scrub(player: *mut Player, place: f32) {
    (*player).scrub(place);
}

/// Follow what [`player_hear`] gets, or stop doing so.
///
/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_mirror(player: *mut Player, on: bool) {
    (*player).mirror(on);
}

/// Sound from a microphone at 24 kHz, in the input.
///
/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_hear(player: *mut Player, length: usize) {
    floats(length, |input| (*player).hear(input));
}

/// Move one control. The numbers follow the order below.
///
/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_touch(player: *mut Player, control: u32, value: f32) {
    if !value.is_finite() {
        return;
    }
    let touch = (*player).touch();
    let colour = &mut touch.colour;
    *match control {
        0 => &mut colour.size,
        1 => &mut colour.jaw,
        2 => &mut colour.tongue,
        3 => &mut colour.lips,
        4 => &mut colour.tension,
        5 => &mut colour.breath,
        6 => &mut colour.metal,
        7 => &mut colour.density,
        8 => &mut colour.twang,
        9 => &mut colour.roughness,
        10 => &mut touch.level,
        11 => &mut touch.bend,
        12 => &mut touch.intonation,
        13 => &mut touch.pace,
        14 => &mut touch.vibrato,
        15 => &mut touch.vibrato_rate,
        16 => &mut touch.glide,
        17 => &mut colour.force,
        _ => return,
    } = value;
}

/// Metal, density and twang of a mode, by its place in the list below.
#[no_mangle]
pub extern "C" fn mode_value(mode: usize, which: u32) -> f32 {
    let name = ["neutral", "curbing", "overdrive", "edge"].get(mode);
    let colour = name.and_then(|name| Colour::mode(name)).unwrap_or_default();
    match which {
        0 => colour.metal,
        1 => colour.density,
        _ => colour.twang,
    }
}

/// Samples from the player, at 24 kHz. They stay valid until the next call.
///
/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_render(player: *mut Player, samples: usize) -> *const f32 {
    static mut BLOCK: [f32; 2048] = [0.0; 2048];
    // SAFETY: a web assembly instance has one thread.
    let block = &mut *std::ptr::addr_of_mut!(BLOCK);
    (*player).render(&mut block[..samples.min(2048)]);
    block.as_ptr()
}

/// The syllable under way, or -1.
///
/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_beat(player: *const Player) -> i32 {
    (*player).beat().map_or(-1, |beat| beat as i32)
}

/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_progress(player: *const Player) -> f32 {
    (*player).progress()
}

/// The spectrum of the mouth right now, in dB for each band.
///
/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_spectrum(player: *const Player) -> *const f32 {
    (*player).shape().spectrum.as_ptr()
}

/// Front to back of the tongue, or how open the mouth is, from 0 to 1.
///
/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_tongue(player: *const Player, open: bool) -> f32 {
    let (x, y) = (*player).tongue();
    if open {
        y
    } else {
        x
    }
}

/// How loud the voice is right now, from 0 to 1.
///
/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_presence(player: *const Player) -> f32 {
    (*player).presence()
}

/// Whether the folds are together.
///
/// # Safety
/// `player` must come from [`player_new`].
#[no_mangle]
pub unsafe extern "C" fn player_voiced(player: *const Player) -> bool {
    (*player).active() && (*player).shape().voiced
}
