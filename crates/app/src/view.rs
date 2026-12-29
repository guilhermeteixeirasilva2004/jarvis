use jarvis_agent_adapters::Live;
use jarvis_agent_core::StepRecord;
use jarvis_tools_adapters::Summary;

/// Quem mostra a conversa: o terminal ou a janela.
pub trait View {
    fn live(&self, event: &Live);
    fn step(&self, step: &StepRecord);
    /// Os arquivos que a última ação mudou.
    fn changed(&self, summary: &Summary);
}
