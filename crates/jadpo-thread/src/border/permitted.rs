//! The one thread that keeps the permissions a border router is given
//! (chunk MT20).
//!
//! Linux holds them for each thread, and a thread has what the one that
//! started it had. A server has many: those that answer requests, the
//! radio's, whose C++ reads what anybody near sends, and those that start
//! other programs. So before it has any other, one [`Permitted`] thread is
//! started to keep them, and the server's first, which starts all the rest,
//! gives them up for good.

use std::sync::mpsc::{Sender, channel};

type Work = Box<dyn FnOnce() + Send>;

/// A thread that has the permissions still, until this is dropped, and
/// starts what is to keep them.
#[derive(Debug)]
pub struct Permitted(Sender<Work>);

impl Permitted {
    /// Has the thread do `work`: what it gives. A thread it starts has the
    /// permissions too.
    pub fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> std::io::Result<T> {
        let gone = |_| std::io::Error::other("the thread with its permissions ended");
        let (done, gives) = channel();
        let work = move || {
            let _ = done.send(work());
        };
        self.0.send(Box::new(work)).map_err(|_| gone(()))?;
        gives.recv().map_err(|_| gone(()))
    }
}

/// Has every thread this process starts from here on, and every program,
/// be without `CAP_NET_ADMIN` and `CAP_NET_RAW`, and the thread that calls
/// this too: all but one, which what it gives has work done by. A server
/// calls it first, before it has a second thread.
pub fn keep_permissions() -> std::io::Result<Permitted> {
    let (work, given) = channel::<Work>();
    std::thread::Builder::new()
        .name("jadpo-permitted".to_string())
        .spawn(move || {
            while let Ok(work) = given.recv() {
                work();
            }
        })?;
    #[cfg(target_os = "linux")]
    {
        give_up()?;
        // async-io starts one thread for the whole process, from whichever
        // first uses it, which would be the border router's.
        async_io::block_on(async_io::Timer::after(std::time::Duration::ZERO));
    }
    Ok(Permitted(work))
}

/// Has the calling thread be without either, for good.
#[cfg(target_os = "linux")]
fn give_up() -> rustix::io::Result<()> {
    use rustix::thread::{
        CapabilitySet, capabilities, clear_ambient_capability_set,
        remove_capability_from_bounding_set, set_capabilities,
    };
    // Those a service manager has passed on to every program, whichever
    // they are.
    clear_ambient_capability_set()?;
    let mut held = capabilities(None)?;
    for one in [CapabilitySet::NET_ADMIN, CapabilitySet::NET_RAW] {
        // The programs of a server that is root would have all that this
        // leaves them, whatever it has itself.
        if held.effective.contains(CapabilitySet::SETPCAP) {
            remove_capability_from_bounding_set(one)?;
        }
        held.effective.remove(one);
        held.permitted.remove(one);
        held.inheritable.remove(one);
    }
    set_capabilities(None, held)
}
