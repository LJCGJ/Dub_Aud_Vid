// Sonda do Vulkan para o whisper.cpp.
//
// O whisper.cpp, compilado com Vulkan, conta as placas ao carregar qualquer
// modelo — mesmo quando vai rodar na CPU. Numa máquina com a biblioteca do
// Vulkan instalada e nenhum driver (servidor, contêiner, máquina virtual,
// sessão remota), a criação da instância lança uma exceção C++. Sem ninguém
// para pegá-la, ela atravessa o Rust e o programa aborta com "Rust cannot
// catch foreign exceptions".
//
// O ggml marca a inicialização como feita ANTES de criar a instância
// (`vk_instance_initialized = true`). Por isso basta provocar a falha aqui,
// uma vez, dentro de um try/catch: a partir daí ele não tenta de novo e
// responde zero placas, e o whisper segue na CPU.

extern "C" int ggml_backend_vk_get_device_count(void);

extern "C" int dub_vulkan_device_count(void) {
    try {
        return ggml_backend_vk_get_device_count();
    } catch (...) {
        return -1;
    }
}
