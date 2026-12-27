use super::*;
use crate::tcp::TcpTarget;

// Keep the TCP control and pinned local endpoint for the entire SOCKS
// association. Each outbound destination independently idles and recovers.
pub(super) async fn relay(
    mut control: TcpStream,
    socket: Arc<TokioUdpSocket>,
    peer: SocketAddr,
    mut client: Option<SocketAddr>,
    context: Arc<SocksContext>,
) -> Result<(), TransportError> {
    let mut flows = crate::group_routing::udp::Relays::new(
        context.geo_policy.clone(),
        context.protector.clone(),
        context.counters.clone(),
        context.traffic_policy.clone(),
        context.udp_idle_timeout,
        context.admission.clone(),
    );
    let mut packet = vec![0; MAX_UDP_DATAGRAM + 1];
    type Reply = (
        u64,
        Option<u64>,
        Vec<u8>,
        Option<crate::l4::stream::BufferLease>,
    );
    let mut dns = JoinSet::<Reply>::new();
    loop {
        tokio::select! {
            biased;
            _=context.cancellation.cancelled()=>return Ok(()),
            result=control.read_u8()=>return udp_control_end(result),
            message=dns.join_next(),if !dns.is_empty()=>{
                let Some(Ok((revision,generation,bytes,_budget)))=message else{continue};
                if context.geo_policy.routing_is_current(revision) && generation==context.protector.network_generation()
                    && let Some(to)=client {
                    socket.send_to(&bytes,to).await?;
                }
            }
            message=flows.rx.recv()=>{
                let Some(reply)=message else{return Ok(())};
                let Some(to)=client else{continue};
                let mut wire=vec![0,0,0];
                crate::proxy_exit::encode_target(&reply.target,&mut wire);
                wire.extend(reply.body);
                if wire.len()>MAX_UDP_DATAGRAM{continue}
                tokio::select!{
                    biased;
                    _=reply.cancel.cancelled()=>continue,
                    sent=socket.send_to(&wire,to)=>{sent?;}
                }
            }
            result=socket.recv_from(&mut packet)=>{
                let (size,source)=match result{
                    Ok(input)=>input,
                    Err(err) if crate::udp_io::is_message_too_long(&err)=>continue,
                    Err(err)=>return Err(err.into()),
                };
                if source.ip()!=peer.ip() || client.is_some_and(|p|p!=source) || size>MAX_UDP_DATAGRAM {continue}
                let Ok(parsed)=decode_udp_request(&packet[..size]) else{continue};
                let target=match &parsed.target{
                    Target::Address(ip)=>TcpTarget::address(SocketAddr::new(*ip,parsed.port)),
                    Target::Domain(name)=>match TcpTarget::new(name,parsed.port){Ok(t)=>t,Err(_)=>continue}
                };
                client.get_or_insert(source);
                if parsed.port==53 {
                    if crate::split_dns::validate_query_bytes(parsed.payload).is_err(){continue}
                    if let Some(address)=target.socket_address()
                        && context.geo_policy.rejects_ip(address.ip()) {continue}
                    if dns.len()>=8{continue}
                    let budget=if let Some(admission)=&context.admission {
                        let Some(hold)=admission.reserve_udp_dns_query(parsed.payload.len()) else{continue};
                        Some(hold)
                    }else{None};
                    let policy=context.geo_policy.freeze_routing();
                    let protector=context.protector.clone();
                    let generation=protector.network_generation();
                    let body=parsed.payload.to_vec();
                    dns.spawn(async move{
                        let mut wire=vec![0,0,0];
                        crate::proxy_exit::encode_target(&target,&mut wire);
                        let answer=crate::split_dns::group_dns(&policy,protector.as_ref(),&body).await;
                        wire.extend(crate::split_dns::limit_udp_response(&body,answer,MAX_UDP_DATAGRAM-wire.len()));
                        (policy.routing_revision(),generation,wire,budget)
                    });
                }else{
                    flows.enqueue(target,bytes::Bytes::copy_from_slice(parsed.payload));
                }
            }
        }
    }
}
