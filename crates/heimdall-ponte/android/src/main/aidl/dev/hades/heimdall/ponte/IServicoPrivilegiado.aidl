package dev.hades.heimdall.ponte;

interface IServicoPrivilegiado {
    // Código reservado pelo Shizuku para encerrar o processo.
    void destroy() = 16777114;

    // Cria, lê, renomeia e apaga `nome` na pasta do Terraria. Devolve um Passo.
    String ciclo(String nome) = 1;

    // Pede nomes proibidos e confere as recusas. Devolve um Passo.
    String recusas() = 2;
}
