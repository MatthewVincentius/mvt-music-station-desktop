//! Playback result ownership and sanitized source failure classification.
//! No extractor configuration or source access is performed here.
use std::sync::{Arc,atomic::{AtomicU64,Ordering}};

#[derive(Clone,Default)]
pub struct PlaybackGeneration(Arc<AtomicU64>);
impl PlaybackGeneration {
    pub fn begin(&self)->u64 { self.0.fetch_add(1,Ordering::SeqCst)+1 }
    pub fn current(&self,generation:u64)->bool {
        self.0.load(Ordering::SeqCst)==generation
    }
    pub fn accepts(&self,generation:u64,current:Option<&str>,incoming:&str)->bool {
        self.current(generation) && current==Some(incoming)
    }
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum PlaybackFailure {
    FormatUnavailable, AccessDenied, AuthenticationRequired, RateLimited,
    Unavailable, Timeout, Network, LocalMedia, Unknown,
}
impl PlaybackFailure {
    pub fn classify(message:&str)->Self {
        let m=message.to_ascii_lowercase();
        if m.contains("requested format is not available") ||
           m.contains("no video formats found") || m.contains("no audio formats") {
            Self::FormatUnavailable
        } else if m.contains("http error 429") || m.contains("too many requests") ||
                  m.contains("rate limit") {
            Self::RateLimited
        } else if m.contains("private video") || m.contains("forbidden") ||
                  m.contains("http error 403") || m.contains("http error 401") ||
                  m.contains("not available in your country") || m.contains("copyright") ||
                  m.contains("age-restricted") || m.contains("access denied") {
            Self::AccessDenied
        } else if m.contains("sign in") || m.contains("login required") ||
                  m.contains("authentication required") {
            Self::AuthenticationRequired
        } else if m.contains("video has been removed") || m.contains("video unavailable") ||
                  m.contains("video is not available") || m.contains("not available for playback") ||
                  m.contains("video youtube tidak ditemukan") || m.contains("http error 404") {
            Self::Unavailable
        } else if m.contains("timed out") || m.contains("timeout") {
            Self::Timeout
        } else if m.contains("network") || m.contains("connection reset") ||
                  m.contains("connection refused") || m.contains("socket") ||
                  m.contains("temporary failure in name resolution") {
            Self::Network
        } else if m.contains("decoder") || m.contains("file audio") ||
                  m.contains("ffmpeg") || m.contains("file not found") {
            Self::LocalMedia
        } else {
            Self::Unknown
        }
    }
    pub fn terminal(self)->bool {
        matches!(self,Self::FormatUnavailable|Self::AccessDenied|
            Self::AuthenticationRequired|Self::RateLimited|Self::Unavailable)
    }
    /// Do not treat a provider refusal as permission to resume/re-resolve.
    /// An explicit Play may load an existing user-authorized local file.
    pub fn may_retry_local(self,local_exists:bool)->bool { local_exists }
    pub fn message(self,en:bool)->&'static str {
        match (self,en) {
            (Self::FormatUnavailable,true)=>"No playable audio format is available from this source. Choose another authorized source or a local file.",
            (Self::FormatUnavailable,false)=>"Sumber ini tidak menyediakan format audio yang dapat diputar. Pilih sumber lain yang mengizinkan atau file lokal.",
            (Self::AccessDenied,true)=>"The source refused playback. Choose a source that permits playback or a local file.",
            (Self::AccessDenied,false)=>"Sumber menolak pemutaran. Pilih sumber yang mengizinkan atau file lokal.",
            (Self::AuthenticationRequired,true)=>"The source requires sign-in or permission. Check the authorized account.",
            (Self::AuthenticationRequired,false)=>"Sumber memerlukan login atau izin. Periksa akun yang berwenang.",
            (Self::RateLimited,true)=>"The source is rate limited. Try an authorized source later.",
            (Self::RateLimited,false)=>"Sumber membatasi permintaan. Coba sumber yang mengizinkan nanti.",
            (Self::Unavailable,true)=>"This recording is unavailable from the source.",
            (Self::Unavailable,false)=>"Rekaman ini tidak tersedia dari sumber.",
            (Self::Timeout,true)=>"Playback startup timed out. Check the connection or use a local file.",
            (Self::Timeout,false)=>"Waktu memuat audio habis. Periksa koneksi atau gunakan file lokal.",
            (Self::Network,true)=>"Playback connection failed. Check the network or use a local file.",
            (Self::Network,false)=>"Koneksi audio gagal. Periksa jaringan atau gunakan file lokal.",
            (Self::LocalMedia,true)=>"The local audio could not be opened or decoded.",
            (Self::LocalMedia,false)=>"Audio lokal tidak dapat dibuka atau didekode.",
            (Self::Unknown,true)=>"Playback could not start. Choose an available authorized source or local file.",
            (Self::Unknown,false)=>"Pemutaran gagal dimulai. Pilih sumber yang tersedia dan mengizinkan atau file lokal.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn format_failures_are_not_retryable_provider_errors() {
        let f=PlaybackFailure::classify("yt-dlp: ERROR: [youtube] FIXTURE Requested format is not available");
        assert_eq!(f,PlaybackFailure::FormatUnavailable);
        assert!(f.terminal());
        assert!(!f.may_retry_local(false));
        assert!(f.may_retry_local(true));
        assert!(!f.message(true).contains("FIXTURE"));
        assert_eq!(PlaybackFailure::classify("HTTP Error 403: Forbidden"),PlaybackFailure::AccessDenied);
        assert!(PlaybackFailure::classify("HTTP Error 429").terminal());
        assert!(PlaybackFailure::classify("Sign in required").terminal());
        assert!(!PlaybackFailure::classify("Connection reset").terminal());
    }
    #[test] fn queued_old_results_never_mutate_the_new_selection() {
        let gate=PlaybackGeneration::default();let first=gate.begin();
        let worker=gate.clone();assert!(worker.current(first));
        let second=gate.begin();
        assert!(!gate.accepts(first,Some("new"),"old"));
        assert!(!gate.accepts(first,Some("same"),"same"));
        assert!(gate.accepts(second,Some("new"),"new"));
        assert!(!gate.accepts(second,None,"new"));
        let _=gate.begin();assert!(!gate.current(second));
    }
    #[test] fn failed_play_button_never_resumes_a_missing_source() {
        let f=PlaybackFailure::FormatUnavailable;
        assert!(!f.may_retry_local(false));
        assert!(f.may_retry_local(true));
        assert!(!PlaybackFailure::Timeout.may_retry_local(false));
    }
}
