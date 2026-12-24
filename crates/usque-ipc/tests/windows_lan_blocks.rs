use prost::Message;
use usque_ipc::agent_v1::{
    AgentCapabilities, AgentRequest, SetWindowsLanBlocksRequest, agent_request,
};

#[test]
fn windows_lan_blocks_are_opt_in_with_append_only_wire_fields() {
    assert!(
        !AgentCapabilities::decode(&[][..])
            .unwrap()
            .windows_lan_blocks
    );
    let caps = AgentCapabilities {
        windows_lan_blocks: true,
        ..Default::default()
    };
    assert_eq!(caps.encode_to_vec(), b"\xd0\x01\x01");
    let request = AgentRequest {
        payload: Some(agent_request::Payload::SetWindowsLanBlocks(
            SetWindowsLanBlocksRequest {
                operation_id: "a".into(),
                expected_journal_generation: 1,
                revision: 2,
                networks: vec!["10.1.2.3/32".into()],
            },
        )),
        ..Default::default()
    };
    let wire = b"\xd2\x02\x14\x0a\x01a\x10\x01\x18\x02\x22\x0b10.1.2.3/32";
    assert_eq!(request.encode_to_vec(), wire);
    assert_eq!(AgentRequest::decode(wire.as_slice()).unwrap(), request);
    for split in 1..wire.len() {
        assert!(AgentRequest::decode(&wire[..split]).is_err());
    }
}
