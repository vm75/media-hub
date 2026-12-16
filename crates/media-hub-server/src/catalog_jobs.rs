//! Bounded caller handles for deduplicated, serial catalog refresh work.
use crate::api::{Error,Result};
use crate::state::Grant;
use serde_json::{json,Value};
use std::{collections::{HashMap,VecDeque},sync::{Arc,Mutex}};

pub type Key=(String,u64,&'static str,Option<String>);

#[derive(Clone)]
enum Phase {Queued,Running,Completed(usize),Failed(String),Canceled}
impl Phase {
    fn active(&self)->bool{matches!(self,Self::Queued|Self::Running)}
    fn value(&self)->Value{match self{
        Self::Queued=>json!({"state":"queued"}),
        Self::Running=>json!({"state":"running"}),
        Self::Completed(count)=>json!({"state":"completed","count":count}),
        Self::Failed(message)=>json!({"state":"failed","error":message,"retryable":true}),
        Self::Canceled=>json!({"state":"canceled"}),
    }}
}

pub struct Job {
    pub key:Key,
    phase:Mutex<Phase>,
}
impl Job {
    pub fn start(&self)->bool {
        let mut phase=self.phase.lock().unwrap();
        if !matches!(*phase,Phase::Queued){return false;}
        *phase=Phase::Running;true
    }
    pub fn finish(&self,result:Result<usize>){
        let mut phase=self.phase.lock().unwrap();
        if matches!(*phase,Phase::Canceled){return;}
        *phase=match result{Ok(count)=>Phase::Completed(count),Err(error)=>Phase::Failed(error.message().to_owned())};
    }
    fn active(&self)->bool{self.phase.lock().unwrap().active()}
    pub fn status(&self)->Value{self.phase.lock().unwrap().value()}
}
struct Handle{client:String,profile:i64,intent:String,job:Arc<Job>}
#[derive(Default)]
struct Registry{jobs:HashMap<Key,Arc<Job>>,handles:HashMap<String,Handle>,order:VecDeque<String>}
#[derive(Default)]
pub struct Jobs(Mutex<Registry>);
impl Jobs{
    pub fn admit(&self,grant:&Grant,key:Key,intent:&str)->Result<(String,Arc<Job>,bool)>{
        let mut state=self.0.lock().unwrap();
        state.jobs.retain(|_,job|job.active());
        if let Some((id,handle))=state.handles.iter().find(|(_,h)|h.client==grant.client&&h.profile==grant.profile&&h.intent==intent&&h.job.key==key&&h.job.active()){
            return Ok((id.clone(),handle.job.clone(),false));
        }
        while state.handles.len()>=128 {
            let Some(pos)=state.order.iter().position(|id|state.handles.get(id).is_none_or(|h|!h.job.active())) else{return Err(Error::busy())};
            if let Some(id)=state.order.remove(pos){state.handles.remove(&id);}
        }
        let (job,created)=if let Some(job)=state.jobs.get(&key){(job.clone(),false)}else{
            if state.jobs.len()>=16{return Err(Error::busy());}
            let job=Arc::new(Job{key:key.clone(),phase:Mutex::new(Phase::Queued)});
            state.jobs.insert(key,job.clone());(job,true)
        };
        let mut random=[0u8;16];getrandom::fill(&mut random).map_err(|_|Error::internal())?;
        let id:String=random.iter().map(|b|format!("{b:02x}")).collect();
        state.order.push_back(id.clone());
        state.handles.insert(id.clone(),Handle{client:grant.client.clone(),profile:grant.profile,intent:intent.to_owned(),job:job.clone()});
        Ok((id,job,created))
    }
    pub fn get(&self,grant:&Grant,id:&str)->Option<Arc<Job>>{
        self.0.lock().unwrap().handles.get(id).filter(|h|h.client==grant.client&&h.profile==grant.profile).map(|h|h.job.clone())
    }
    pub fn withdraw(&self,grant:&Grant,id:&str)->bool{
        let mut state=self.0.lock().unwrap();
        if !state.handles.get(id).is_some_and(|h|h.client==grant.client&&h.profile==grant.profile){return false;}
        let handle=state.handles.remove(id).unwrap();
        state.order.retain(|other|other!=id);
        if !state.handles.values().any(|h|Arc::ptr_eq(&h.job,&handle.job)){
            let mut phase=handle.job.phase.lock().unwrap();
            // Never interrupt a portal command or another maintenance scan.
            if matches!(*phase,Phase::Queued){*phase=Phase::Canceled;}
        }
        true
    }
    pub fn interested(&self,key:&Key)->bool{
        self.0.lock().unwrap().handles.values().any(|h|h.job.key==*key&&h.job.active())
    }
}
