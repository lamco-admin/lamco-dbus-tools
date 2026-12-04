#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    lamco_dbus_tools::fuzzing::introspection(data);
});
