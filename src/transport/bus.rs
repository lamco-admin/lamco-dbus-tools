//! A connection to a bus, and questions to the bus itself. Layer 1.
//!
//! Every message sent here carries the flag that forbids starting a service,
//! and every destination is the bus's own name: Nothing this module sends
//! reaches a service or starts one. Each question is counted, so a capture
//! can say what the instrument asked.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use zbus::proxy::{CacheProperties, MethodFlags};
use zbus::{Connection, Proxy, connection};
use zbus::{OwnedVariant, Variant};

use crate::fault::{BusError, Fault};
use crate::record::{Native, ResKind};

/// The bus's own name, path and interface.
pub(crate) const DRIVER: &str = "org.freedesktop.DBus";
const DRIVER_PATH: &str = "/org/freedesktop/DBus";

/// Which bus a command looks at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    Session,
    System,
    /// The accessibility bus, a bus of its own beside the session bus.
    Accessibility,
    Address(String),
}

impl Target {
    /// How a capture and a person name the bus.
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Session => "session".to_owned(),
            Self::System => "system".to_owned(),
            Self::Accessibility => "accessibility".to_owned(),
            Self::Address(address) => format!("address {address}"),
        }
    }
}

/// How the address of a bus was found, when it had to be looked up.
#[derive(Debug, Clone)]
pub(crate) struct Resolution {
    pub address: String,
    /// `environment` (`AT_SPI_BUS_ADDRESS`) or `service` (`org.a11y.Bus`).
    pub from: &'static str,
    /// Calls made to a service to find it. Each carried the no-start flag.
    pub service_calls: u64,
}

/// An open connection with the count of what was asked through it.
pub(crate) struct Bus {
    pub target: Target,
    pub resolution: Option<Resolution>,
    conn: Connection,
    asked: AtomicU64,
}

const A11Y_NAME: &str = "org.a11y.Bus";
const A11Y_PATH: &str = "/org/a11y/bus";

/// The accessibility bus's address: From `AT_SPI_BUS_ADDRESS` where the
/// session sets it, else asked of the service that launches the bus, on the
/// session bus. That call goes to a service and is layer 3. It carries the
/// no-start flag, so a launcher that isn't running is reported and not started.
async fn accessibility_address() -> Result<Resolution, Fault> {
    if let Some(address) = std::env::var("AT_SPI_BUS_ADDRESS")
        .ok()
        .filter(|a| !a.is_empty())
    {
        return Ok(Resolution {
            address,
            from: "environment",
            service_calls: 0,
        });
    }
    let session = Connection::session().await.map_err(|e| {
        Fault::not_available(format!(
            "no session bus to ask for the accessibility bus: {e}"
        ))
    })?;
    let proxy: Proxy<'_> = zbus::proxy::Builder::new(&session)
        .destination(A11Y_NAME)
        .path(A11Y_PATH)
        .interface(A11Y_NAME)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(|e| fault_of(&e, "addressing org.a11y.Bus"))?;
    let address: Option<String> = proxy
        .call_with_flags("GetAddress", MethodFlags::NO_AUTO_START, &())
        .await
        .map_err(|e| {
            let mut fault = fault_of(&e, "org.a11y.Bus.GetAddress");
            fault.message.push_str(
                ". The service that launches the accessibility bus isn't running, or refused; dbussee doesn't start it",
            );
            fault
        })?;
    let address = address.ok_or_else(|| Fault::failed("org.a11y.Bus.GetAddress: no reply"))?;
    Ok(Resolution {
        address,
        from: "service",
        service_calls: 1,
    })
}

/// A fault from what a bus or the library answered. A name nobody owns is
/// "not available", a refusal is "refused", and the bus's own error name and
/// message are kept either way.
pub(crate) fn fault_of(error: &zbus::Error, doing: &str) -> Fault {
    use zbus::DBusError as _;
    // The library hands back an error the bus named in one of two forms: As
    // the name it read off the wire, or, for the names of the D-Bus standard,
    // as one of its own error values. Both keep the bus's name and message.
    let (name, message) = match error {
        zbus::Error::MethodError(name, message, _) => (name.to_string(), message.clone()),
        zbus::Error::FDO(standard) => (
            standard.name().to_string(),
            standard.description().map(str::to_owned),
        ),
        other => return Fault::failed(format!("{doing}: {other}")),
    };
    let raised = BusError { name, message };
    let text = format!("{doing}: {raised}");
    let fault = match raised.name.as_str() {
        "org.freedesktop.DBus.Error.NameHasNoOwner"
        | "org.freedesktop.DBus.Error.ServiceUnknown" => Fault::not_available(text),
        "org.freedesktop.DBus.Error.AccessDenied" | "org.freedesktop.DBus.Error.AuthFailed" => {
            Fault::refused(text)
        }
        _ => Fault::failed(text),
    };
    fault.raised_as(raised)
}

impl Bus {
    /// Connects to `target`. A bus that isn't there is "not available".
    pub(crate) async fn connect(target: Target) -> Result<Self, Fault> {
        let resolution = match &target {
            Target::Accessibility => Some(accessibility_address().await?),
            _ => None,
        };
        let conn = match (&target, &resolution) {
            (Target::Session, _) => Connection::session().await,
            (Target::System, _) => Connection::system().await,
            (Target::Address(address), _) => {
                connection::Builder::address(address.as_str()).build().await
            }
            (Target::Accessibility, found) => {
                let address = found.as_ref().map_or("", |r| r.address.as_str());
                connection::Builder::address(address).build().await
            }
        }
        .map_err(|e| {
            Fault::not_available(format!("no connection to the {} bus: {e}", target.label()))
        })?;
        Ok(Self {
            target,
            resolution,
            conn,
            asked: AtomicU64::new(0),
        })
    }

    /// The connection itself, for a monitor, which needs one of its own.
    /// The connection, for a command that sends what it builds itself.
    pub(crate) fn connection(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn into_connection(self) -> Connection {
        self.conn
    }

    /// The name the bus gave this connection.
    pub(crate) fn unique_name(&self) -> Option<String> {
        self.conn.unique_name().map(ToString::to_string)
    }

    /// How many questions were asked through this connection.
    pub(crate) fn asked(&self) -> u64 {
        self.asked.load(Ordering::Relaxed)
    }

    async fn driver(&self, interface: &'static str) -> Result<Proxy<'static>, Fault> {
        zbus::proxy::Builder::new(&self.conn)
            .destination(DRIVER)
            .path(DRIVER_PATH)
            .interface(interface)
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .map_err(|e| fault_of(&e, "addressing the bus"))
    }

    /// One method of the bus itself, with the no-start flag.
    async fn ask<B, R>(
        &self,
        interface: &'static str,
        method: &'static str,
        body: &B,
    ) -> Result<R, Fault>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType + Sync,
        R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
    {
        let proxy = self.driver(interface).await?;
        self.asked.fetch_add(1, Ordering::Relaxed);
        let doing = format!("{interface}.{method}");
        proxy
            .call_with_flags(method, MethodFlags::NO_AUTO_START, body)
            .await
            .map_err(|e| fault_of(&e, &doing))?
            .ok_or_else(|| Fault::failed(format!("{doing}: no reply")))
    }

    /// A service's description of the object at `path`, with the no-start
    /// flag: Never a service that isn't running.
    pub(crate) async fn introspect(&self, destination: &str, path: &str) -> Result<String, Fault> {
        let doing = format!("Introspect of {path} on {destination}");
        let proxy: Proxy<'static> = zbus::proxy::Builder::new(&self.conn)
            .destination(destination.to_owned())
            .path(path.to_owned())
            .interface("org.freedesktop.DBus.Introspectable")
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .map_err(|e| fault_of(&e, &doing))?;
        self.asked.fetch_add(1, Ordering::Relaxed);
        proxy
            .call_with_flags("Introspect", MethodFlags::NO_AUTO_START, &())
            .await
            .map_err(|e| fault_of(&e, &doing))?
            .ok_or_else(|| Fault::failed(format!("{doing}: no reply")))
    }

    pub(crate) async fn id(&self) -> Result<String, Fault> {
        self.ask(DRIVER, "GetId", &()).await
    }

    pub(crate) async fn names(&self) -> Result<Vec<String>, Fault> {
        self.ask(DRIVER, "ListNames", &()).await
    }

    pub(crate) async fn activatable_names(&self) -> Result<Vec<String>, Fault> {
        self.ask(DRIVER, "ListActivatableNames", &()).await
    }

    pub(crate) async fn owner(&self, name: &str) -> Result<String, Fault> {
        self.ask(DRIVER, "GetNameOwner", &(name,)).await
    }

    /// The process the bus names for a connection.
    pub(crate) async fn pid(&self, name: &str) -> Result<u32, Fault> {
        self.ask(DRIVER, "GetConnectionUnixProcessID", &(name,))
            .await
    }

    /// The user the bus names for a connection.
    pub(crate) async fn unix_user(&self, name: &str) -> Result<u32, Fault> {
        self.ask(DRIVER, "GetConnectionUnixUser", &(name,)).await
    }

    pub(crate) async fn queued_owners(&self, name: &str) -> Result<Vec<String>, Fault> {
        self.ask(DRIVER, "ListQueuedOwners", &(name,)).await
    }

    /// What the bus knows of the process behind a connection, as it sent it.
    pub(crate) async fn credentials(&self, name: &str) -> Result<Native, Fault> {
        let fields: HashMap<String, OwnedVariant> = self
            .ask(DRIVER, "GetConnectionCredentials", &(name,))
            .await?;
        Ok(native_of_fields(&fields))
    }

    /// One property of the bus itself.
    pub(crate) async fn property(&self, name: &str) -> Result<Native, Fault> {
        let value: OwnedVariant = self
            .ask("org.freedesktop.DBus.Properties", "Get", &(DRIVER, name))
            .await?;
        Ok(native_of(&value))
    }

    /// dbus-daemon's statistics of one connection.
    pub(crate) async fn connection_stats(&self, unique: &str) -> Result<Native, Fault> {
        let fields: HashMap<String, OwnedVariant> = self
            .ask(
                "org.freedesktop.DBus.Debug.Stats",
                "GetConnectionStats",
                &(unique,),
            )
            .await?;
        Ok(native_of_fields(&fields))
    }

    /// The bus's own statistics, where it gives them.
    pub(crate) async fn stats(&self) -> Result<Native, Fault> {
        let fields: HashMap<String, OwnedVariant> = self
            .ask("org.freedesktop.DBus.Debug.Stats", "GetStats", &())
            .await?;
        Ok(native_of_fields(&fields))
    }
}

fn native_of_fields(fields: &HashMap<String, OwnedVariant>) -> Native {
    let mut pairs: Vec<(String, Native)> = fields
        .iter()
        .map(|(key, value)| (key.clone(), native_of(value)))
        .collect();
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    Native::Map(pairs)
}

/// A D-Bus value as a record value, keeping its type. A file descriptor is a
/// marker and never a number: It names a live handle, not a value.
pub(crate) fn native_of(value: &Variant<'_>) -> Native {
    match value {
        Variant::U8(v) => Native::U32(u32::from(*v)),
        Variant::Bool(v) => Native::Bool(*v),
        Variant::I16(v) => Native::I32(i32::from(*v)),
        Variant::U16(v) => Native::U32(u32::from(*v)),
        Variant::I32(v) => Native::I32(*v),
        Variant::U32(v) => Native::U32(*v),
        Variant::I64(v) => Native::I64(*v),
        Variant::U64(v) => Native::U64(*v),
        Variant::F64(v) => Native::F64(*v),
        Variant::Str(v) => Native::Str(v.to_string()),
        Variant::Signature(v) => Native::Str(v.to_string()),
        Variant::ObjectPath(v) => Native::Str(v.to_string()),
        Variant::Variant(inner) => native_of(inner),
        Variant::Array(items) => {
            let bytes: Option<Vec<u8>> = items
                .iter()
                .map(|item| {
                    if let Variant::U8(b) = item {
                        Some(*b)
                    } else {
                        None
                    }
                })
                .collect();
            match bytes {
                Some(bytes) if !bytes.is_empty() => Native::Bytes(bytes),
                _ => Native::List(items.iter().map(native_of).collect()),
            }
        }
        Variant::Dict(dict) => Native::Map(
            dict.iter()
                .map(|(key, value)| (native_of(key).to_text(), native_of(value)))
                .collect(),
        ),
        Variant::Structure(fields) => Native::List(fields.fields().iter().map(native_of).collect()),
        Variant::Fd(_) => Native::OpaqueRes {
            kind: ResKind::LiveHandle,
            meta: vec![("what".to_owned(), Native::Str("file descriptor".to_owned()))],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_standard_error_keeps_its_name_in_either_form() {
        use crate::fault::FaultKind;
        let standard = zbus::Error::FDO(Box::new(zbus::fdo::Error::AccessDenied(
            "Rejected".to_owned(),
        )));
        let fault = fault_of(&standard, "asking");
        assert_eq!(fault.kind, FaultKind::Refused);
        let raised = fault.bus_error.expect("the bus's error");
        assert_eq!(raised.name, "org.freedesktop.DBus.Error.AccessDenied");
        assert_eq!(raised.message.as_deref(), Some("Rejected"));
    }

    #[test]
    fn a_value_keeps_its_type_and_bytes_stay_bytes() {
        assert!(matches!(native_of(&Variant::U32(7)), Native::U32(7)));
        assert!(matches!(native_of(&Variant::I64(-7)), Native::I64(-7)));
        let label = Variant::from(vec![117u8, 110, 0]);
        assert!(matches!(native_of(&label), Native::Bytes(bytes) if bytes == [117, 110, 0]));
        let groups = Variant::from(vec![10u32, 1000]);
        assert_eq!(native_of(&groups).to_text(), "[10, 1000]");
    }

    #[test]
    fn a_name_nobody_owns_is_not_available_and_a_refusal_is_refused() {
        use crate::fault::FaultKind;
        let error = |name: &str| {
            let name = zbus::names::OwnedErrorName::try_from(name).unwrap();
            let message = zbus::message::Message::method_call("/", "M")
                .build(&())
                .unwrap();
            zbus::Error::MethodError(name, Some("why".to_owned()), message)
        };
        let gone = fault_of(
            &error("org.freedesktop.DBus.Error.NameHasNoOwner"),
            "asking",
        );
        assert_eq!(gone.kind, FaultKind::NotAvailable);
        assert_eq!(
            gone.bus_error.unwrap().name,
            "org.freedesktop.DBus.Error.NameHasNoOwner"
        );
        assert_eq!(
            fault_of(&error("org.freedesktop.DBus.Error.AccessDenied"), "asking").kind,
            FaultKind::Refused
        );
        assert_eq!(
            fault_of(&error("org.bus1.DBus.Error.Whatever"), "asking").kind,
            FaultKind::Failed
        );
    }
}
