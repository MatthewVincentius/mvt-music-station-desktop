use std::{ffi::OsString, io};
use winreg::{enums::*, RegKey};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "MVT Music Station";

fn command() -> io::Result<OsString> {
    let mut cmd = OsString::from("\"");
    cmd.push(std::env::current_exe()?);
    cmd.push("\"");
    Ok(cmd)
}

pub fn enabled() -> io::Result<bool> {
    let result = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN)
        .and_then(|key| key.get_value::<OsString, _>(VALUE));
    match result {
        Ok(value) => Ok(value == command()?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub fn set(enabled: bool) -> io::Result<()> {
    let root = RegKey::predef(HKEY_CURRENT_USER);
    if enabled {
        let (key, _) = root.create_subkey_with_flags(RUN, KEY_SET_VALUE)?;
        key.set_value(VALUE, &command()?)
    } else {
        match root
            .open_subkey_with_flags(RUN, KEY_SET_VALUE)
            .and_then(|key| key.delete_value(VALUE))
        {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}
