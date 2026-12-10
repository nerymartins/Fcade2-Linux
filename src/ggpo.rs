use ggpo_sys::{
    GGPOPlayer, GGPOPlayerType_GGPO_PLAYERTYPE_LOCAL, GGPOPlayerType_GGPO_PLAYERTYPE_REMOTE,
    GGPOSession, GGPOSessionCallbacks,
};
use std::ffi::CString;
use std::mem::size_of;
use std::net::Ipv4Addr;
use std::os::raw::{c_char, c_int, c_void};
use std::ptr::NonNull;

const _: () = assert!(ggpo_sys::GGPO_MAX_PLAYERS >= 2);

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidGameName,
    InvalidPlayerCount,
    InvalidInputSize,
    InvalidPort,
    InvalidPlayerNumber,
    MissingCallback,
    Native(ggpo_sys::GGPOErrorCode),
}

pub struct Session {
    raw: NonNull<GGPOSession>,
    player_count: c_int,
    input_size: c_int,
}

impl Session {
    pub fn start(
        game: &str,
        local_port: u16,
        player_count: c_int,
        input_size: c_int,
        mut callbacks: GGPOSessionCallbacks,
    ) -> Result<Self, Error> {
        let game = CString::new(game).map_err(|_| Error::InvalidGameName)?;
        if !(2..=ggpo_sys::GGPO_MAX_PLAYERS as c_int).contains(&player_count) {
            return Err(Error::InvalidPlayerCount);
        }
        if input_size <= 0 {
            return Err(Error::InvalidInputSize);
        }
        if callbacks.begin_game.is_none()
            || callbacks.save_game_state.is_none()
            || callbacks.load_game_state.is_none()
            || callbacks.log_game_state.is_none()
            || callbacks.free_buffer.is_none()
            || callbacks.advance_frame.is_none()
            || callbacks.on_event.is_none()
        {
            return Err(Error::MissingCallback);
        }

        let mut raw = std::ptr::null_mut();
        let result = unsafe {
            ggpo_sys::ggpo_start_session(
                &mut raw,
                &mut callbacks,
                game.as_ptr(),
                player_count,
                input_size,
                local_port,
            )
        };
        if !ggpo_sys::GGPO_SUCCEEDED(result) {
            if let Some(session) = NonNull::new(raw) {
                unsafe {
                    ggpo_sys::ggpo_close_session(session.as_ptr());
                }
            }
            return Err(Error::Native(result));
        }
        let raw = NonNull::new(raw).ok_or(Error::Native(
            ggpo_sys::GGPOErrorCode_GGPO_ERRORCODE_GENERAL_FAILURE,
        ))?;
        Ok(Self {
            raw,
            player_count,
            input_size,
        })
    }

    pub fn add_local_player(&mut self, player_number: c_int) -> Result<c_int, Error> {
        self.add_player(local_player(player_number, self.player_count)?)
    }

    pub fn add_remote_player(
        &mut self,
        player_number: c_int,
        address: Ipv4Addr,
        port: u16,
    ) -> Result<c_int, Error> {
        self.add_player(remote_player(
            player_number,
            address,
            port,
            self.player_count,
        )?)
    }

    pub fn idle(&mut self, timeout_ms: c_int) -> Result<(), Error> {
        self.check(unsafe { ggpo_sys::ggpo_idle(self.raw.as_ptr(), timeout_ms) })
    }

    pub fn add_local_input(&mut self, handle: c_int, input: &mut [u8]) -> Result<(), Error> {
        if input.len() != self.input_size as usize {
            return Err(Error::InvalidInputSize);
        }
        let size = c_int::try_from(input.len()).map_err(|_| Error::InvalidInputSize)?;
        self.check(unsafe {
            ggpo_sys::ggpo_add_local_input(
                self.raw.as_ptr(),
                handle,
                input.as_mut_ptr().cast::<c_void>(),
                size,
            )
        })
    }

    pub fn synchronize_input(
        &mut self,
        inputs: &mut [u8],
        disconnect_flags: Option<&mut c_int>,
    ) -> Result<(), Error> {
        let expected = self.player_count as usize * self.input_size as usize;
        if inputs.len() < expected {
            return Err(Error::InvalidInputSize);
        }
        let size = c_int::try_from(inputs.len()).map_err(|_| Error::InvalidInputSize)?;
        let flags = disconnect_flags.map_or(std::ptr::null_mut(), |flags| flags);
        self.check(unsafe {
            ggpo_sys::ggpo_synchronize_input(
                self.raw.as_ptr(),
                inputs.as_mut_ptr().cast::<c_void>(),
                size,
                flags,
            )
        })
    }

    pub fn advance_frame(&mut self) -> Result<(), Error> {
        self.check(unsafe { ggpo_sys::ggpo_advance_frame(self.raw.as_ptr()) })
    }

    fn add_player(&mut self, mut player: GGPOPlayer) -> Result<c_int, Error> {
        let mut handle = ggpo_sys::GGPO_INVALID_HANDLE;
        self.check(unsafe {
            ggpo_sys::ggpo_add_player(self.raw.as_ptr(), &mut player, &mut handle)
        })?;
        Ok(handle)
    }

    fn check(&self, result: ggpo_sys::GGPOErrorCode) -> Result<(), Error> {
        if ggpo_sys::GGPO_SUCCEEDED(result) {
            Ok(())
        } else {
            Err(Error::Native(result))
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            ggpo_sys::ggpo_close_session(self.raw.as_ptr());
        }
    }
}

fn local_player(player_number: c_int, player_count: c_int) -> Result<GGPOPlayer, Error> {
    validate_player_number(player_number, player_count)?;
    Ok(GGPOPlayer {
        size: size_of::<GGPOPlayer>() as c_int,
        type_: GGPOPlayerType_GGPO_PLAYERTYPE_LOCAL,
        player_num: player_number,
        u: ggpo_sys::GGPOPlayer__bindgen_ty_1 {
            local: ggpo_sys::GGPOPlayer__bindgen_ty_1__bindgen_ty_1 { _address: 0 },
        },
    })
}

fn remote_player(
    player_number: c_int,
    address: Ipv4Addr,
    port: u16,
    player_count: c_int,
) -> Result<GGPOPlayer, Error> {
    validate_player_number(player_number, player_count)?;
    if port == 0 {
        return Err(Error::InvalidPort);
    }
    let address = address.to_string();
    let mut ip_address = [0 as c_char; 32];
    for (destination, source) in ip_address.iter_mut().zip(address.bytes()) {
        *destination = source as c_char;
    }
    Ok(GGPOPlayer {
        size: size_of::<GGPOPlayer>() as c_int,
        type_: GGPOPlayerType_GGPO_PLAYERTYPE_REMOTE,
        player_num: player_number,
        u: ggpo_sys::GGPOPlayer__bindgen_ty_1 {
            remote: ggpo_sys::GGPOPlayer__bindgen_ty_1__bindgen_ty_2 { ip_address, port },
        },
    })
}

fn validate_player_number(player_number: c_int, player_count: c_int) -> Result<(), Error> {
    if !(1..=player_count).contains(&player_number) {
        return Err(Error::InvalidPlayerNumber);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;
    use std::net::UdpSocket;
    use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    static ACTIVE_SESSION: AtomicPtr<GGPOSession> = AtomicPtr::new(std::ptr::null_mut());
    static RUNNING_EVENTS: AtomicUsize = AtomicUsize::new(0);
    static ROLLBACK_ADVANCES: AtomicUsize = AtomicUsize::new(0);

    struct ActiveSessionGuard(*mut GGPOSession);

    impl ActiveSessionGuard {
        fn new(session: &Session) -> Self {
            Self(ACTIVE_SESSION.swap(session.raw.as_ptr(), Ordering::SeqCst))
        }
    }

    impl Drop for ActiveSessionGuard {
        fn drop(&mut self) {
            ACTIVE_SESSION.store(self.0, Ordering::SeqCst);
        }
    }

    fn with_active_session<T>(session: &mut Session, f: impl FnOnce(&mut Session) -> T) -> T {
        let _guard = ActiveSessionGuard::new(session);
        f(session)
    }

    fn callbacks() -> GGPOSessionCallbacks {
        GGPOSessionCallbacks {
            begin_game: Some(begin_game),
            save_game_state: Some(save_game_state),
            load_game_state: Some(load_game_state),
            log_game_state: Some(log_game_state),
            free_buffer: Some(free_buffer),
            advance_frame: Some(advance_frame),
            on_event: Some(on_event),
        }
    }

    unsafe extern "C" fn begin_game(_: *const c_char) -> bool {
        true
    }

    unsafe extern "C" fn save_game_state(
        buffer: *mut *mut u8,
        len: *mut c_int,
        checksum: *mut c_int,
        _: c_int,
    ) -> bool {
        if buffer.is_null() || len.is_null() || checksum.is_null() {
            return false;
        }
        unsafe {
            *buffer = Box::into_raw(Box::new(0));
            *len = 1;
            *checksum = 0;
        }
        true
    }

    unsafe extern "C" fn load_game_state(buffer: *mut u8, len: c_int) -> bool {
        !buffer.is_null() && len == 1
    }

    unsafe extern "C" fn log_game_state(_: *mut c_char, _: *mut u8, _: c_int) -> bool {
        true
    }

    unsafe extern "C" fn free_buffer(buffer: *mut c_void) {
        if !buffer.is_null() {
            unsafe {
                drop(Box::from_raw(buffer.cast::<u8>()));
            }
        }
    }

    unsafe extern "C" fn advance_frame(_: c_int) -> bool {
        let session = ACTIVE_SESSION.load(Ordering::SeqCst);
        if session.is_null() {
            return false;
        }
        ROLLBACK_ADVANCES.fetch_add(1, Ordering::SeqCst);
        let mut inputs = [0; 2];
        unsafe {
            ggpo_sys::GGPO_SUCCEEDED(ggpo_sys::ggpo_synchronize_input(
                session,
                inputs.as_mut_ptr().cast::<c_void>(),
                inputs.len() as c_int,
                std::ptr::null_mut(),
            )) && ggpo_sys::GGPO_SUCCEEDED(ggpo_sys::ggpo_advance_frame(session))
        }
    }

    unsafe extern "C" fn on_event(event: *mut ggpo_sys::GGPOEvent) -> bool {
        if event.is_null() {
            return false;
        }
        if unsafe { (*event).code } == ggpo_sys::GGPOEventCode_GGPO_EVENTCODE_RUNNING {
            RUNNING_EVENTS.fetch_add(1, Ordering::SeqCst);
        }
        true
    }

    fn available_udp_port() -> u16 {
        UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    #[test]
    fn remote_player_matches_upstream_player_layout_and_endpoint() {
        let player = remote_player(2, Ipv4Addr::new(203, 0, 113, 9), 7000, 2).unwrap();
        assert_eq!(player.size as usize, size_of::<GGPOPlayer>());
        assert_eq!(player.type_, GGPOPlayerType_GGPO_PLAYERTYPE_REMOTE);
        assert_eq!(player.player_num, 2);

        let remote = unsafe { player.u.remote };
        let address = unsafe { CStr::from_ptr(remote.ip_address.as_ptr()) };
        assert_eq!(address.to_str().unwrap(), "203.0.113.9");
        assert_eq!(remote.port, 7000);
    }

    #[test]
    fn player_number_must_fit_the_session() {
        assert!(matches!(
            local_player(0, 2),
            Err(Error::InvalidPlayerNumber)
        ));
        assert!(matches!(
            remote_player(3, Ipv4Addr::LOCALHOST, 7000, 2),
            Err(Error::InvalidPlayerNumber)
        ));
    }

    #[test]
    fn remote_player_requires_a_nonzero_port() {
        assert!(matches!(
            remote_player(2, Ipv4Addr::LOCALHOST, 0, 2),
            Err(Error::InvalidPort)
        ));
    }

    #[test]
    fn two_native_sessions_complete_the_p2p_handshake_and_exchange_inputs() {
        RUNNING_EVENTS.store(0, Ordering::SeqCst);
        ROLLBACK_ADVANCES.store(0, Ordering::SeqCst);
        let port_a = available_udp_port();
        let port_b = loop {
            let port = available_udp_port();
            if port != port_a {
                break port;
            }
        };

        let mut session_a = Session::start("loopback-test", port_a, 2, 1, callbacks()).unwrap();
        let mut session_b = Session::start("loopback-test", port_b, 2, 1, callbacks()).unwrap();
        let player_a = session_a.add_local_player(1).unwrap();
        session_a
            .add_remote_player(2, Ipv4Addr::LOCALHOST, port_b)
            .unwrap();
        let player_b = session_b.add_local_player(2).unwrap();
        session_b
            .add_remote_player(1, Ipv4Addr::LOCALHOST, port_a)
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(8);
        while RUNNING_EVENTS.load(Ordering::SeqCst) < 2 && Instant::now() < deadline {
            with_active_session(&mut session_a, |session| session.idle(0)).unwrap();
            with_active_session(&mut session_b, |session| session.idle(0)).unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(RUNNING_EVENTS.load(Ordering::SeqCst), 2);

        for frame in 0..4u8 {
            let mut input_a = [frame];
            let mut input_b = [frame + 10];
            with_active_session(&mut session_a, |session| {
                session.add_local_input(player_a, &mut input_a)
            })
            .unwrap();
            with_active_session(&mut session_b, |session| {
                session.add_local_input(player_b, &mut input_b)
            })
            .unwrap();
            with_active_session(&mut session_a, |session| session.idle(0)).unwrap();
            with_active_session(&mut session_b, |session| session.idle(0)).unwrap();

            let mut inputs_a = [0; 2];
            with_active_session(&mut session_a, |session| {
                session.synchronize_input(&mut inputs_a, None)
            })
            .unwrap();
            assert_eq!(inputs_a, [frame, frame + 10]);
            with_active_session(&mut session_a, |session| session.advance_frame()).unwrap();

            let mut inputs_b = [0; 2];
            with_active_session(&mut session_b, |session| {
                session.synchronize_input(&mut inputs_b, None)
            })
            .unwrap();
            assert_eq!(inputs_b, [frame, frame + 10]);
            with_active_session(&mut session_b, |session| session.advance_frame()).unwrap();
        }

        for frame in 0..2u8 {
            let mut input_a = [50 + frame];
            with_active_session(&mut session_a, |session| {
                session.add_local_input(player_a, &mut input_a)
            })
            .unwrap();
            let mut inputs_a = [0; 2];
            with_active_session(&mut session_a, |session| {
                session.synchronize_input(&mut inputs_a, None)
            })
            .unwrap();
            with_active_session(&mut session_a, |session| session.advance_frame()).unwrap();
        }

        for frame in 0..2u8 {
            let mut input_b = [70 + frame];
            with_active_session(&mut session_b, |session| {
                session.add_local_input(player_b, &mut input_b)
            })
            .unwrap();
            with_active_session(&mut session_b, |session| session.idle(0)).unwrap();
            let mut inputs_b = [0; 2];
            with_active_session(&mut session_b, |session| {
                session.synchronize_input(&mut inputs_b, None)
            })
            .unwrap();
            with_active_session(&mut session_b, |session| session.advance_frame()).unwrap();
            with_active_session(&mut session_a, |session| session.idle(0)).unwrap();
        }

        for _ in 0..8 {
            with_active_session(&mut session_a, |session| session.idle(0)).unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            ROLLBACK_ADVANCES.load(Ordering::SeqCst) > 0,
            "late remote inputs should trigger deterministic replay"
        );
    }
}
