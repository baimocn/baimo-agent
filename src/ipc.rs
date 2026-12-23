use anyhow::{Result, ensure};
use tokio::{io::AsyncReadExt, net::UnixStream};
use zbus::zvariant::OwnedFd;

pub const NAME: &str = "io.github.baimocn.Agent1";
pub const PATH: &str = "/io/github/baimocn/Agent1";
pub const LIMIT: usize = 32 * 1024;

pub async fn proxy() -> Result<zbus::Proxy<'static>> {
    let bus = zbus::connection::Builder::session()?
        .method_timeout(std::time::Duration::from_secs(50))
        .build()
        .await?;
    Ok(zbus::Proxy::new_owned(bus, NAME, PATH, NAME).await?)
}

pub async fn stream(prompt: &str, target: &str, allow_remote: bool) -> Result<Answer> {
    let fd: OwnedFd = proxy()
        .await?
        .call("OpenStream", &(prompt, target, allow_remote))
        .await?;
    let socket = std::os::unix::net::UnixStream::from(std::os::fd::OwnedFd::from(fd));
    socket.set_nonblocking(true)?;
    Ok(Answer {
        reader: UnixStream::from_std(socket)?,
        total: 0,
    })
}
pub struct Answer {
    reader: UnixStream,
    total: usize,
}
impl Answer {
    pub async fn next(&mut self) -> Result<Option<String>> {
        let Self { reader, total } = self;
        let n = reader.read_u32().await? as usize;
        if n == 0 {
            return Ok(None);
        }
        *total += n;
        ensure!(*total <= 1024 * 1024, "answer too large");
        let mut buf = vec![0; n];
        reader.read_exact(&mut buf).await?;
        Ok(Some(String::from_utf8(buf)?))
    }
}
