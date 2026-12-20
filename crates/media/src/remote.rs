use std::{
    collections::HashMap,
    fmt,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

pub use serde;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::types::CallError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, thiserror::Error)]
pub enum TransportError {
    #[error("the peer is unreachable")]
    Disconnected,
    #[error("a message could not be encoded or decoded")]
    Malformed,
    #[error("the peer holds no object {0}")]
    UnknownObject(u64),
}

impl From<TransportError> for CallError {
    fn from(_: TransportError) -> Self {
        Self::Disconnected
    }
}

pub trait Link: Send + Sync {
    fn call(&self, message: Vec<u8>) -> Result<Vec<u8>, TransportError>;

    fn post(&self, message: Vec<u8>);
}

pub trait Servant: Send + Sync {
    fn serve(&self, request: &[u8], endpoint: &Endpoint) -> Vec<u8>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Handle(u64);

impl Handle {
    const INERT: Self = Self(0);
}

#[derive(Serialize, Deserialize)]
enum Envelope {
    Invoke(Handle),
    Release(Handle),
}

#[derive(Clone)]
pub struct Endpoint {
    state: Arc<EndpointState>,
}

struct EndpointState {
    link: Box<dyn Link>,
    exports: Mutex<Exports>,
}

#[derive(Default)]
struct Exports {
    last: u64,
    servants: HashMap<Handle, Arc<dyn Servant>>,
}

impl Endpoint {
    pub fn new(link: impl Link + 'static) -> Self {
        Self {
            state: Arc::new(EndpointState {
                link: Box::new(link),
                exports: Mutex::default(),
            }),
        }
    }

    pub fn export(&self, servant: Box<dyn Servant>) -> Handle {
        self.state.export(servant)
    }

    pub fn import(&self, handle: Handle) -> Proxy {
        Proxy {
            state: Arc::downgrade(&self.state),
            handle,
        }
    }

    pub fn serve(&self, message: &[u8]) -> Vec<u8> {
        match postcard::take_from_bytes::<Envelope>(message) {
            Ok((Envelope::Invoke(handle), request)) => self.state.servant(handle).map_or_else(
                || fault(TransportError::UnknownObject(handle.0)),
                |servant| servant.serve(request, self),
            ),
            Ok((Envelope::Release(handle), _)) => {
                self.state.release(handle);
                reply::<()>(None)
            }
            Err(_) => fault(TransportError::Malformed),
        }
    }
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Endpoint")
            .field("exports", &self.state.exports().servants.len())
            .finish()
    }
}

impl EndpointState {
    fn exports(&self) -> MutexGuard<'_, Exports> {
        self.exports.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn export(&self, servant: Box<dyn Servant>) -> Handle {
        let mut exports = self.exports();
        exports.last += 1;
        let handle = Handle(exports.last);
        exports.servants.insert(handle, Arc::from(servant));
        handle
    }

    fn servant(&self, handle: Handle) -> Option<Arc<dyn Servant>> {
        self.exports().servants.get(&handle).cloned()
    }

    fn release(&self, handle: Handle) {
        let released = self.exports().servants.remove(&handle);
        drop(released);
    }
}

pub struct Proxy {
    state: Weak<EndpointState>,
    handle: Handle,
}

impl Proxy {
    pub fn call<Q: Serialize, R: DeserializeOwned>(&self, request: &Q) -> Result<R, TransportError> {
        let state = self.state.upgrade().ok_or(TransportError::Disconnected)?;
        let reply = state
            .link
            .call(envelope(&Envelope::Invoke(self.handle), request)?)?;
        postcard::from_bytes::<Result<Option<R>, TransportError>>(&reply)
            .map_err(|_| TransportError::Malformed)??
            .ok_or(TransportError::Malformed)
    }

    pub fn post<Q: Serialize>(&self, request: &Q) {
        self.send(&Envelope::Invoke(self.handle), request);
    }

    pub fn export(&self, servant: Box<dyn Servant>) -> Handle {
        self.state
            .upgrade()
            .map_or(Handle::INERT, |state| state.export(servant))
    }

    fn send<Q: Serialize>(&self, header: &Envelope, request: &Q) {
        if let (Some(state), Ok(message)) = (self.state.upgrade(), envelope(header, request)) {
            state.link.post(message);
        }
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.send(&Envelope::Release(self.handle), &());
    }
}

impl fmt::Debug for Proxy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("Proxy").field(&self.handle).finish()
    }
}

pub fn exclusive<T, Q, R>(target: Box<T>, dispatch: fn(&mut T, Q, &Endpoint) -> Option<R>) -> Box<dyn Servant>
where
    T: ?Sized + Send + 'static,
    Q: DeserializeOwned + 'static,
    R: Serialize + 'static,
{
    Box::new(ExclusiveServant {
        dispatch,
        target: Mutex::new(target),
    })
}

pub fn shared<T, Q, R>(target: Box<T>, dispatch: fn(&T, Q, &Endpoint) -> Option<R>) -> Box<dyn Servant>
where
    T: ?Sized + Send + Sync + 'static,
    Q: DeserializeOwned + 'static,
    R: Serialize + 'static,
{
    Box::new(SharedServant { dispatch, target })
}

struct ExclusiveServant<T: ?Sized, Q, R> {
    dispatch: fn(&mut T, Q, &Endpoint) -> Option<R>,
    target: Mutex<Box<T>>,
}

impl<T, Q, R> Servant for ExclusiveServant<T, Q, R>
where
    T: ?Sized + Send,
    Q: DeserializeOwned,
    R: Serialize,
{
    fn serve(&self, request: &[u8], endpoint: &Endpoint) -> Vec<u8> {
        postcard::from_bytes(request).map_or_else(
            |_| fault(TransportError::Malformed),
            |request| {
                let mut target = self.target.lock().unwrap_or_else(PoisonError::into_inner);
                reply((self.dispatch)(&mut **target, request, endpoint))
            },
        )
    }
}

struct SharedServant<T: ?Sized, Q, R> {
    dispatch: fn(&T, Q, &Endpoint) -> Option<R>,
    target: Box<T>,
}

impl<T, Q, R> Servant for SharedServant<T, Q, R>
where
    T: ?Sized + Send + Sync,
    Q: DeserializeOwned,
    R: Serialize,
{
    fn serve(&self, request: &[u8], endpoint: &Endpoint) -> Vec<u8> {
        postcard::from_bytes(request).map_or_else(
            |_| fault(TransportError::Malformed),
            |request| reply((self.dispatch)(&self.target, request, endpoint)),
        )
    }
}

fn envelope<Q: Serialize>(header: &Envelope, request: &Q) -> Result<Vec<u8>, TransportError> {
    let message = postcard::to_stdvec(header).map_err(|_| TransportError::Malformed)?;
    postcard::to_extend(request, message).map_err(|_| TransportError::Malformed)
}

fn reply<R: Serialize>(response: Option<R>) -> Vec<u8> {
    postcard::to_stdvec(&Ok::<_, TransportError>(response))
        .unwrap_or_else(|_| fault(TransportError::Malformed))
}

fn fault(error: TransportError) -> Vec<u8> {
    postcard::to_stdvec(&Err::<Option<()>, _>(error)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Unreachable;

    impl Link for Unreachable {
        fn call(&self, _: Vec<u8>) -> Result<Vec<u8>, TransportError> {
            Err(TransportError::Disconnected)
        }

        fn post(&self, _: Vec<u8>) {}
    }

    fn outcome(reply: &[u8]) -> Result<Option<u32>, TransportError> {
        postcard::from_bytes(reply).unwrap()
    }

    fn doubler(factor: u32) -> Box<dyn Servant> {
        shared(Box::new(factor), |target, request: u32, _| Some(target * request))
    }

    fn invoke(handle: Handle, request: u32) -> Vec<u8> {
        envelope(&Envelope::Invoke(handle), &request).unwrap()
    }

    #[test]
    fn transport_errors_become_disconnected_call_errors() {
        for error in [
            TransportError::Disconnected,
            TransportError::Malformed,
            TransportError::UnknownObject(7),
        ] {
            assert_eq!(CallError::from(error), CallError::Disconnected);
        }
    }

    #[test]
    fn an_exported_object_answers_invocations_with_its_reply() {
        let endpoint = Endpoint::new(Unreachable);
        let handle = endpoint.export(doubler(2));
        assert_eq!(outcome(&endpoint.serve(&invoke(handle, 21))), Ok(Some(42)));
    }

    #[test]
    fn exported_objects_get_fresh_non_zero_handles() {
        let endpoint = Endpoint::new(Unreachable);
        let first = endpoint.export(doubler(1));
        let second = endpoint.export(doubler(1));
        assert_ne!(first, Handle::INERT);
        assert_ne!(first, second);
    }

    #[test]
    fn invoking_a_released_object_reports_it_unknown() {
        let endpoint = Endpoint::new(Unreachable);
        let handle = endpoint.export(doubler(2));
        endpoint.serve(&envelope(&Envelope::Release(handle), &()).unwrap());
        assert_eq!(
            outcome(&endpoint.serve(&invoke(handle, 1))),
            Err(TransportError::UnknownObject(handle.0))
        );
    }

    #[test]
    fn garbage_is_answered_with_a_malformed_fault() {
        let endpoint = Endpoint::new(Unreachable);
        let handle = endpoint.export(doubler(2));
        let mut truncated = envelope(&Envelope::Invoke(handle), &()).unwrap();
        truncated.truncate(2);
        for message in [vec![], vec![0xff; 12], vec![9, 1], truncated] {
            assert_eq!(
                outcome(&endpoint.serve(&message)),
                Err(TransportError::Malformed),
                "{message:?}"
            );
        }
    }

    #[test]
    fn a_proxy_without_its_endpoint_is_disconnected() {
        let proxy = Endpoint::new(Unreachable).import(Handle(1));
        assert_eq!(proxy.call::<_, u32>(&1_u32), Err(TransportError::Disconnected));
        assert_eq!(proxy.export(doubler(1)), Handle::INERT);
    }

    #[test]
    fn a_failing_link_surfaces_as_disconnected() {
        let endpoint = Endpoint::new(Unreachable);
        assert_eq!(
            endpoint.import(Handle(1)).call::<_, u32>(&1_u32),
            Err(TransportError::Disconnected)
        );
    }
}
