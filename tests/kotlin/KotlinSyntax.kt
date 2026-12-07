import com.intellij.openapi.util.Disposer
import com.intellij.psi.PsiErrorElement
import com.intellij.psi.util.PsiTreeUtil
import org.jetbrains.kotlin.cli.jvm.compiler.KotlinCoreEnvironment
import org.jetbrains.kotlin.cli.jvm.compiler.EnvironmentConfigFiles
import org.jetbrains.kotlin.config.CompilerConfiguration
import org.jetbrains.kotlin.psi.KtPsiFactory
import java.io.File

fun main(args: Array<String>) {
    val lifetime = Disposer.newDisposable()
    try {
        val env = KotlinCoreEnvironment.createForProduction(lifetime, CompilerConfiguration(), EnvironmentConfigFiles.JVM_CONFIG_FILES)
        val factory = KtPsiFactory(env.project)
        var failures = 0
        args.forEach { path ->
            val file = factory.createFile(File(path).name, File(path).readText())
            val errors = PsiTreeUtil.collectElementsOfType(file, PsiErrorElement::class.java)
            if (errors.isEmpty()) println("SYNTAX PASS $path")
            errors.forEach { e -> println("SYNTAX ERROR $path:${e.textOffset}: ${e.errorDescription}"); failures++ }
        }
        check(failures == 0) { "$failures syntax errors" }
        println("${args.size} Kotlin files parsed; dependency resolution and Android compilation were NOT tested")
    } finally { Disposer.dispose(lifetime) }
}
