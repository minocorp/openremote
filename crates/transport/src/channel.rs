use bytes::Bytes;
use openremote_proto::Message;
use openremote_proto::frame::{self, Decoder, FrameError};
use quinn::{
    ClosedStream, Connection, ConnectionError, ReadError, ReadExactError, RecvStream, SendStream, WriteError,
};

const READ_CHUNK: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    Control,
    Input,
    Events,
    Refine,
    Clipboard,
    File,
}

impl Channel {
    const ALL: [Self; 6] = [
        Self::Control,
        Self::Input,
        Self::Events,
        Self::Refine,
        Self::Clipboard,
        Self::File,
    ];

    pub const fn priority(self) -> i32 {
        match self {
            Self::Input => 3,
            Self::Control => 2,
            Self::Events => 1,
            Self::Refine | Self::Clipboard => 0,
            Self::File => -1,
        }
    }

    pub const fn is_bidirectional(self) -> bool {
        matches!(self, Self::Control | Self::Clipboard | Self::File)
    }

    const fn tag(self) -> u8 {
        match self {
            Self::Control => 1,
            Self::Input => 2,
            Self::Events => 3,
            Self::Refine => 4,
            Self::Clipboard => 5,
            Self::File => 6,
        }
    }

    fn from_tag(tag: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|channel| channel.tag() == tag)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ChannelError {
    #[error("connection lost: {0}")]
    Connection(#[from] ConnectionError),
    #[error("stream write failed: {0}")]
    Write(#[from] WriteError),
    #[error("stream read failed: {0}")]
    Read(#[from] ReadError),
    #[error("stream already closed")]
    ClosedStream(#[from] ClosedStream),
    #[error("bad stream message: {0}")]
    Frame(#[from] FrameError),
    #[error("stream ended before its channel tag")]
    Untagged,
    #[error("unknown channel tag {0}")]
    UnknownTag(u8),
    #[error("{0:?} does not run on this kind of stream")]
    WrongStreamKind(Channel),
    #[error("stream ended in the middle of a message")]
    Truncated,
}

#[derive(Debug)]
pub struct MessageSender {
    stream: SendStream,
}

impl MessageSender {
    pub async fn send<M: Message>(&mut self, message: &M) -> Result<(), ChannelError> {
        Ok(self.stream.write_chunk(frame::encode(message)?).await?)
    }

    pub async fn send_raw(&mut self, bytes: Bytes) -> Result<(), ChannelError> {
        Ok(self.stream.write_chunk(bytes).await?)
    }

    pub fn finish(&mut self) -> Result<(), ChannelError> {
        Ok(self.stream.finish()?)
    }

    pub fn into_stream(self) -> SendStream {
        self.stream
    }
}

#[derive(Debug)]
pub struct MessageReceiver {
    stream: RecvStream,
    decoder: Decoder,
}

impl MessageReceiver {
    pub async fn next<M: Message + Default>(&mut self) -> Result<Option<M>, ChannelError> {
        loop {
            if let Some(message) = self.decoder.message()? {
                return Ok(Some(message));
            }
            match self.stream.read_chunk(READ_CHUNK, true).await? {
                Some(chunk) => self.decoder.push(&chunk.bytes),
                None if self.decoder.buffered() == 0 => return Ok(None),
                None => return Err(ChannelError::Truncated),
            }
        }
    }

    pub fn into_raw(mut self) -> (Bytes, RecvStream) {
        (self.decoder.take_remaining(), self.stream)
    }
}

pub async fn open_uni(connection: &Connection, channel: Channel) -> Result<MessageSender, ChannelError> {
    expect_kind(channel, false)?;
    tagged_sender(connection.open_uni().await?, channel).await
}

pub async fn open_bi(
    connection: &Connection,
    channel: Channel,
) -> Result<(MessageSender, MessageReceiver), ChannelError> {
    expect_kind(channel, true)?;
    let (send, recv) = connection.open_bi().await?;
    Ok((tagged_sender(send, channel).await?, receiver(recv)))
}

pub async fn accept_uni(connection: &Connection) -> Result<(Channel, MessageReceiver), ChannelError> {
    let mut recv = connection.accept_uni().await?;
    let channel = read_tag(&mut recv).await?;
    expect_kind(channel, false)?;
    Ok((channel, receiver(recv)))
}

pub async fn accept_bi(
    connection: &Connection,
) -> Result<(Channel, MessageSender, MessageReceiver), ChannelError> {
    let (send, mut recv) = connection.accept_bi().await?;
    let channel = read_tag(&mut recv).await?;
    expect_kind(channel, true)?;
    send.set_priority(channel.priority())?;
    Ok((channel, MessageSender { stream: send }, receiver(recv)))
}

async fn tagged_sender(mut stream: SendStream, channel: Channel) -> Result<MessageSender, ChannelError> {
    stream.set_priority(channel.priority())?;
    stream.write_all(&[channel.tag()]).await?;
    Ok(MessageSender { stream })
}

async fn read_tag(stream: &mut RecvStream) -> Result<Channel, ChannelError> {
    let mut tag = [0];
    stream.read_exact(&mut tag).await.map_err(|error| match error {
        ReadExactError::FinishedEarly(_) => ChannelError::Untagged,
        ReadExactError::ReadError(read) => ChannelError::Read(read),
    })?;
    Channel::from_tag(tag[0]).ok_or(ChannelError::UnknownTag(tag[0]))
}

fn receiver(stream: RecvStream) -> MessageReceiver {
    MessageReceiver {
        stream,
        decoder: Decoder::new(),
    }
}

fn expect_kind(channel: Channel, bidirectional: bool) -> Result<(), ChannelError> {
    if channel.is_bidirectional() == bidirectional {
        Ok(())
    } else {
        Err(ChannelError::WrongStreamKind(channel))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priorities_follow_the_channel_table() {
        let priorities: Vec<i32> = Channel::ALL.iter().map(|channel| channel.priority()).collect();
        assert_eq!(priorities, vec![2, 3, 1, 0, 0, -1]);
    }

    #[test]
    fn control_clipboard_and_file_are_the_bidirectional_channels() {
        let bidirectional: Vec<Channel> = Channel::ALL
            .into_iter()
            .filter(|channel| channel.is_bidirectional())
            .collect();
        assert_eq!(
            bidirectional,
            vec![Channel::Control, Channel::Clipboard, Channel::File]
        );
    }

    #[test]
    fn every_channel_has_a_distinct_tag_that_maps_back() {
        for channel in Channel::ALL {
            assert_eq!(Channel::from_tag(channel.tag()), Some(channel));
        }
        assert_eq!(Channel::from_tag(0), None);
        assert_eq!(Channel::from_tag(7), None);
    }

    #[test]
    fn a_channel_cannot_be_opened_on_the_wrong_kind_of_stream() {
        assert!(expect_kind(Channel::Input, false).is_ok());
        assert!(matches!(
            expect_kind(Channel::Input, true),
            Err(ChannelError::WrongStreamKind(Channel::Input))
        ));
        assert!(matches!(
            expect_kind(Channel::File, false),
            Err(ChannelError::WrongStreamKind(Channel::File))
        ));
    }
}
